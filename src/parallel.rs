//! Bounded ordered frame scheduling and execution.
//!
//! Producers receive frame numbers in ascending issue order and may complete
//! them out of order, while completed jobs count against a fixed in-flight
//! bound until the ordered sink can release their buffers. A failed job is
//! surfaced at its exact ordered position and terminates the schedule instead
//! of being silently skipped or reordered. The threaded executor uses only
//! `std`, catches producer panics, and supports cooperative cancellation.

use crate::encode::{FFmpegEncoder, RawVideoExport, VideoMetadata};
use crate::scene::Scene;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

/// One frame result released in presentation order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameEmission<T> {
    frame: u32,
    result: Result<T, String>,
}

impl<T> FrameEmission<T> {
    /// Zero-based frame number.
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Borrow the producer result for this frame.
    pub fn result(&self) -> &Result<T, String> {
        &self.result
    }

    /// Consume the emission and return the producer result.
    pub fn into_result(self) -> Result<T, String> {
        self.result
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum JobState<T> {
    Pending,
    Completed(Result<T, String>),
}

/// Bounded scheduler for independent frame jobs with ordered output.
///
/// Frames are issued from `0..frame_count` in ascending order. At most
/// `max_inflight` issued, pending or completed-but-not-yet-emittable jobs are
/// retained at once; completed jobs count against this bound because their
/// buffers are still live while earlier frames are missing.
#[derive(Clone, Debug)]
pub struct OrderedFrameScheduler<T> {
    frame_count: u32,
    max_inflight: usize,
    next_issue: u32,
    next_output: u32,
    jobs: BTreeMap<u32, JobState<T>>,
    failed_frame: Option<u32>,
    terminal_failure: Option<(u32, String)>,
}

impl<T> OrderedFrameScheduler<T> {
    /// Create a scheduler for a non-zero frame count and non-zero in-flight cap.
    pub fn new(frame_count: u32, max_inflight: usize) -> Result<Self, String> {
        if frame_count == 0 {
            return Err("frame_count must be greater than zero".to_string());
        }
        if max_inflight == 0 {
            return Err("max_inflight must be greater than zero".to_string());
        }
        Ok(OrderedFrameScheduler {
            frame_count,
            max_inflight,
            next_issue: 0,
            next_output: 0,
            jobs: BTreeMap::new(),
            failed_frame: None,
            terminal_failure: None,
        })
    }

    /// Total frames in the schedule.
    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// Maximum number of live frame buffers.
    pub fn max_inflight(&self) -> usize {
        self.max_inflight
    }

    /// Next frame number available for issue, or `frame_count` when exhausted.
    pub fn next_issue(&self) -> u32 {
        self.next_issue
    }

    /// Next frame number the ordered sink is waiting for.
    pub fn next_output(&self) -> u32 {
        self.next_output
    }

    /// Number of issued jobs whose buffers remain live.
    pub fn in_flight(&self) -> usize {
        self.jobs.len()
    }

    /// Issue the next independent frame job when capacity remains.
    ///
    /// Returns `None` when every frame is issued, the in-flight bound is full,
    /// or any producer failure has been recorded. Issue order is always
    /// ascending even though producers may complete out of order.
    pub fn try_issue(&mut self) -> Option<u32> {
        if self.next_issue >= self.frame_count
            || self.jobs.len() >= self.max_inflight
            || self.failed_frame.is_some()
            || self.terminal_failure.is_some()
        {
            return None;
        }
        let frame = self.next_issue;
        self.next_issue += 1;
        self.jobs.insert(frame, JobState::Pending);
        Some(frame)
    }

    /// Record one producer completion and drain every contiguous result.
    ///
    /// Returned emissions always start at the current output frame and have no
    /// gaps. If one emitted result is an error it is the final emission: later
    /// frames are never reordered ahead of it, and the scheduler enters a
    /// terminal failed state. Unknown, out-of-range, duplicate or post-failure
    /// completions are rejected without mutating the schedule.
    pub fn complete(
        &mut self,
        frame: u32,
        result: Result<T, String>,
    ) -> Result<Vec<FrameEmission<T>>, String> {
        if let Some((failed_frame, message)) = &self.terminal_failure {
            return Err(format!(
                "scheduler already failed at frame {failed_frame}: {message}"
            ));
        }
        if frame >= self.frame_count {
            return Err(format!(
                "frame {frame} outside 0..{} for {} frames",
                self.frame_count, self.frame_count
            ));
        }
        {
            let Some(slot) = self.jobs.get_mut(&frame) else {
                return Err(format!(
                    "frame {frame} was not issued or was already emitted"
                ));
            };
            if matches!(slot, JobState::Completed(_)) {
                return Err(format!("frame {frame} completed more than once"));
            }
            if result.is_err() {
                self.failed_frame = Some(frame);
            }
            *slot = JobState::Completed(result);
        }
        Ok(self.drain_ready())
    }

    /// Verify that every frame emitted successfully with no missing result.
    ///
    /// A terminal producer failure, an incomplete issued job, or a frame that
    /// was never issued is an explicit error. Successful completion requires
    /// every frame `0..frame_count` to have been emitted in order.
    pub fn finish(&self) -> Result<(), String> {
        if let Some((frame, message)) = &self.terminal_failure {
            return Err(format!("frame {frame} failed: {message}"));
        }
        if self.next_output < self.frame_count {
            let frame = self.next_output;
            let reason = match self.jobs.get(&frame) {
                Some(JobState::Pending) => "issued job is still in flight",
                Some(JobState::Completed(_)) => "completed job was not drained",
                None => "frame was never issued",
            };
            return Err(format!("missing result for frame {frame}: {reason}"));
        }
        if !self.jobs.is_empty() {
            return Err("scheduler has unemitted jobs after the final frame".to_string());
        }
        Ok(())
    }

    fn drain_ready(&mut self) -> Vec<FrameEmission<T>> {
        let mut emissions = Vec::new();
        loop {
            if self.terminal_failure.is_some()
                || !matches!(
                    self.jobs.get(&self.next_output),
                    Some(JobState::Completed(_))
                )
            {
                break;
            }
            let frame = self.next_output;
            let state = self
                .jobs
                .remove(&frame)
                .expect("contiguous completed job must exist");
            let JobState::Completed(result) = state else {
                unreachable!("contiguous emitted job must be completed")
            };
            let failed = result.is_err();
            if let Err(message) = &result {
                self.terminal_failure = Some((frame, message.clone()));
            }
            emissions.push(FrameEmission { frame, result });
            self.next_output += 1;
            if failed {
                break;
            }
        }
        emissions
    }
}

/// Cooperative cancellation shared by an executor and its render callbacks.
///
/// Cancelling one clone is visible to every clone. Cancellation is graceful:
/// the executor stops issuing new frames and drains already issued frames in
/// order. Rust cannot kill a running thread, so long render callbacks should
/// inspect [`CancellationToken::is_cancelled`] at safe interruption points.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Create an uncancelled token.
    pub fn new() -> Self {
        CancellationToken {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Request cancellation for every clone of this token.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Bounds for the threaded frame executor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParallelExecutorConfig {
    workers: usize,
    max_inflight: usize,
}

impl ParallelExecutorConfig {
    /// Create a non-zero worker count and in-flight buffer bound.
    pub fn new(workers: usize, max_inflight: usize) -> Result<Self, String> {
        if workers == 0 {
            return Err("workers must be greater than zero".to_string());
        }
        if max_inflight == 0 {
            return Err("max_inflight must be greater than zero".to_string());
        }
        Ok(ParallelExecutorConfig {
            workers,
            max_inflight,
        })
    }

    /// Maximum worker threads used for rendering.
    pub fn workers(&self) -> usize {
        self.workers
    }

    /// Maximum issued frames whose results or in-progress work remain live.
    pub fn max_inflight(&self) -> usize {
        self.max_inflight
    }
}

enum WorkerRequest {
    Render(u32),
    Stop,
}

struct WorkerCompletion<T> {
    worker: usize,
    frame: u32,
    result: Result<T, String>,
}

/// Execute independent frame render callbacks on a bounded worker pool.
///
/// Frames are issued in ascending order to at most `config.workers()` scoped
/// threads. Completed results count against `config.max_inflight()` until they
/// are emitted, so a slow first frame cannot cause unbounded buffering. `sink`
/// runs on the calling thread and receives contiguous results in presentation
/// order. A producer error or panic is delivered at its exact ordered position
/// as the final emission, then returned as an error by this function. A sink
/// error also cancels remaining work.
///
/// Cancellation stops issuing new frames but drains already issued frames in
/// order. Because thread cancellation in Rust is cooperative, render callbacks
/// receive a token and long-running work should check it. If every frame was
/// already issued before cancellation, the drained schedule may still complete
/// successfully.
pub fn execute_parallel_frames<T, R, S>(
    frame_count: u32,
    config: ParallelExecutorConfig,
    cancellation: CancellationToken,
    render: R,
    mut sink: S,
) -> Result<(), String>
where
    T: Send,
    R: Fn(u32, CancellationToken) -> Result<T, String> + Sync,
    S: FnMut(u32, Result<T, String>) -> Result<(), String>,
{
    if frame_count == 0 {
        return Err("frame_count must be greater than zero".to_string());
    }

    let worker_count = config.workers.min(frame_count as usize);
    let (result_tx, result_rx) = mpsc::channel::<WorkerCompletion<T>>();
    let render = &render;

    thread::scope(|scope| {
        // Keep request senders inside the scope body. If the sink or thread
        // creation panics, dropping them closes every worker channel before
        // the scope joins, so idle workers cannot block shutdown forever.
        let mut worker_senders = Vec::with_capacity(worker_count);
        let mut idle_workers = VecDeque::new();
        for worker in 0..worker_count {
            let (request_tx, request_rx) = mpsc::channel::<WorkerRequest>();
            worker_senders.push(request_tx);
            idle_workers.push_back(worker);
            let worker_result_tx = result_tx.clone();
            let worker_cancellation = cancellation.clone();
            scope.spawn(move || {
                while let Ok(request) = request_rx.recv() {
                    match request {
                        WorkerRequest::Stop => break,
                        WorkerRequest::Render(frame) => {
                            let job_cancellation = worker_cancellation.clone();
                            let result =
                                catch_unwind(AssertUnwindSafe(|| render(frame, job_cancellation)))
                                    .unwrap_or_else(|_| {
                                        Err(format!("frame {frame} panicked during rendering"))
                                    });
                            if worker_result_tx
                                .send(WorkerCompletion {
                                    worker,
                                    frame,
                                    result,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            });
        }
        drop(result_tx);

        let mut pending: BTreeMap<u32, Result<T, String>> = BTreeMap::new();
        let mut next_issue = 0_u32;
        let mut next_output = 0_u32;
        let mut live_frames = 0_usize;
        let mut awaiting_completion = 0_usize;
        let mut stop_issue = false;
        let mut terminal_error = None;

        while next_output < frame_count && terminal_error.is_none() {
            while terminal_error.is_none()
                && !stop_issue
                && !cancellation.is_cancelled()
                && next_issue < frame_count
                && live_frames < config.max_inflight
            {
                let Some(worker) = idle_workers.pop_front() else {
                    break;
                };
                if worker_senders[worker]
                    .send(WorkerRequest::Render(next_issue))
                    .is_err()
                {
                    terminal_error = Some(format!(
                        "worker {worker} disconnected before frame {next_issue}"
                    ));
                    break;
                }
                next_issue += 1;
                live_frames += 1;
                awaiting_completion += 1;
            }

            let mut drained_any = false;
            while terminal_error.is_none() {
                let Some(result) = pending.remove(&next_output) else {
                    break;
                };
                drained_any = true;
                live_frames -= 1;
                let frame = next_output;
                next_output += 1;
                let producer_error = result.as_ref().err().cloned();
                if let Err(message) = sink(frame, result) {
                    terminal_error = Some(format!("sink failed at frame {frame}: {message}"));
                    cancellation.cancel();
                    break;
                }
                if let Some(message) = producer_error {
                    terminal_error = Some(format!("frame {frame} failed: {message}"));
                    cancellation.cancel();
                    break;
                }
            }
            if drained_any {
                continue;
            }

            if terminal_error.is_some() || next_output >= frame_count {
                break;
            }
            if awaiting_completion == 0 {
                if cancellation.is_cancelled() {
                    break;
                }
                terminal_error = Some(format!(
                    "parallel executor stalled before frame {next_output}"
                ));
                break;
            }

            let completion = match result_rx.recv() {
                Ok(completion) => completion,
                Err(_) => {
                    terminal_error = Some(
                        "parallel workers disconnected before all frames completed".to_string(),
                    );
                    break;
                }
            };
            awaiting_completion -= 1;
            idle_workers.push_back(completion.worker);
            if completion.result.is_err() {
                stop_issue = true;
            }
            pending.insert(completion.frame, completion.result);
        }

        for sender in &worker_senders {
            let _ = sender.send(WorkerRequest::Stop);
        }

        if let Some(message) = terminal_error {
            Err(message)
        } else if next_output == frame_count {
            Ok(())
        } else if cancellation.is_cancelled() {
            Err(format!(
                "parallel execution cancelled before frame {next_output}"
            ))
        } else {
            Err(format!(
                "parallel executor stopped before frame {next_output}"
            ))
        }
    })
}

/// Number of frame buffers retained per worker by [`render_scene_mp4`].
///
/// Keeping twice the worker count live lets completed out-of-order work retain
/// useful pipeline overlap without making memory usage proportional to the
/// scene length.
pub const PARALLEL_INFLIGHT_PER_WORKER: usize = 2;

/// Render a validated scene through the bounded worker pool into an MP4.
///
/// Independent raster jobs are issued in ascending frame order, completed on
/// the configured worker count, and passed to exactly one ordered FFmpeg input
/// stream. `workers` must be non-zero. At most `workers *
/// PARALLEL_INFLIGHT_PER_WORKER` frame buffers are live at once. Raster errors
/// and panics surface at their exact presentation position and abort the
/// incomplete export; encoder failures likewise terminate scheduling.
pub fn render_scene_mp4(
    scene: &Scene,
    output: impl Into<PathBuf>,
    workers: usize,
) -> Result<VideoMetadata, String> {
    if workers == 0 {
        return Err("workers must be greater than zero".to_string());
    }
    let max_inflight = workers
        .checked_mul(PARALLEL_INFLIGHT_PER_WORKER)
        .ok_or_else(|| "workers is too large for the in-flight bound".to_string())?;
    let config = ParallelExecutorConfig::new(workers, max_inflight)?;
    let output = output.into();
    validate_mp4_output_path(&output)?;
    match fs::symlink_metadata(&output) {
        Ok(_) => {
            return Err(format!(
                "parallel MP4 output {} already exists; refusing to overwrite",
                output.display()
            ));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "parallel MP4 output metadata failed for {}: {error}",
                output.display()
            ));
        }
    }
    let staged = StagedMp4::create(&output)?;
    let export = RawVideoExport::new(scene.width, scene.height, scene.fps, staged.video.clone())?;
    let mut encoder = FFmpegEncoder::spawn(export)?;
    execute_parallel_frames(
        scene.frames,
        config,
        CancellationToken::new(),
        |frame, _cancellation| crate::raster::render_frame(scene, frame),
        |_frame, result| {
            let Ok(rendered) = result else {
                // The executor reports producer errors at their exact ordered
                // position after this sink returns, preserving the root cause.
                return Ok(());
            };
            encoder.write_frame(rendered.bytes())
        },
    )?;
    encoder.finish()?;
    let metadata = crate::encode::verify_playable_video(
        &staged.video,
        scene.width,
        scene.height,
        scene.fps,
        scene.frames,
    )?;
    publish_verified_mp4(&staged.video, &output)?;
    Ok(metadata)
}

fn publish_verified_mp4(staged: &Path, output: &Path) -> Result<(), String> {
    match fs::hard_link(staged, output) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            return Err(format!(
                "parallel MP4 output {} already exists; refusing to overwrite",
                output.display()
            ));
        }
        Err(_) => {
            // FAT32 and some network filesystems do not support hard links.
            // Copy publication is slower but still refuses existing outputs
            // atomically with create_new, and failed copies are removed.
        }
    }

    let mut created_destination = false;
    let copy_result = (|| -> Result<(), String> {
        let mut input = fs::File::open(staged).map_err(|error| {
            format!(
                "failed to open verified staged MP4 {}: {error}",
                staged.display()
            )
        })?;
        let input_len = input.metadata().map_err(|error| {
            format!(
                "failed to inspect verified staged MP4 {}: {error}",
                staged.display()
            )
        })?;
        let mut destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .map_err(|error| {
                if error.kind() == ErrorKind::AlreadyExists {
                    format!(
                        "parallel MP4 output {} already exists; refusing to overwrite",
                        output.display()
                    )
                } else {
                    format!(
                        "failed to create parallel MP4 output {}: {error}",
                        output.display()
                    )
                }
            })?;
        created_destination = true;
        let copied = io::copy(&mut input, &mut destination).map_err(|error| {
            format!(
                "failed to copy verified MP4 into {}: {error}",
                output.display()
            )
        })?;
        if copied != input_len.len() {
            return Err(format!(
                "copied {copied} MP4 bytes, expected {}",
                input_len.len()
            ));
        }
        Ok(())
    })();
    if copy_result.is_err() && created_destination {
        let _ = fs::remove_file(output);
    }
    copy_result
}

static STAGED_MP4_COUNTER: AtomicU64 = AtomicU64::new(0);

struct StagedMp4 {
    directory: PathBuf,
    video: PathBuf,
}

impl StagedMp4 {
    fn create(output: &Path) -> Result<Self, String> {
        let parent = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        for _ in 0..100 {
            let sequence = STAGED_MP4_COUNTER.fetch_add(1, Ordering::Relaxed);
            let directory_name =
                OsString::from(format!(".flash-parallel-{}-{sequence}.tmp", process::id()));
            let directory = parent.join(directory_name);
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(StagedMp4 {
                        video: directory.join("output.mp4"),
                        directory,
                    });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "failed to create staged MP4 directory {}: {error}",
                        directory.display()
                    ));
                }
            }
        }
        Err("failed to create staged MP4 directory: too many collisions".to_string())
    }
}

impl Drop for StagedMp4 {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.video);
        let _ = fs::remove_dir(&self.directory);
    }
}

fn validate_mp4_output_path(path: &Path) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    if extension.as_deref() == Some("mp4") {
        Ok(())
    } else {
        Err("parallel MP4 output path must use the .mp4 extension".to_string())
    }
}
