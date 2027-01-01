//! Bounded ordered frame scheduling.
//!
//! This module is an executor-agnostic state machine. Producers receive frame
//! numbers in ascending issue order and may complete them out of order, while
//! the scheduler buffers completed jobs only up to a fixed in-flight bound and
//! emits contiguous results to one ordered sink. A failed job is surfaced at
//! its exact ordered position and terminates the schedule instead of being
//! silently skipped or reordered.

use std::collections::BTreeMap;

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
