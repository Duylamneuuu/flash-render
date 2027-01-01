use flash_render::parallel::{
    execute_parallel_frames, CancellationToken, OrderedFrameScheduler, ParallelExecutorConfig,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::thread;

fn ok(value: &str) -> Result<String, String> {
    Ok(value.to_string())
}

fn emission_pairs(
    emissions: Vec<flash_render::parallel::FrameEmission<String>>,
) -> Vec<(u32, String)> {
    emissions
        .into_iter()
        .map(|emission| {
            let frame = emission.frame();
            (frame, emission.into_result().unwrap())
        })
        .collect()
}

#[test]
fn rejects_zero_boundaries_and_one_in_flight_still_makes_progress() {
    assert!(OrderedFrameScheduler::<String>::new(0, 1)
        .unwrap_err()
        .contains("frame_count"));
    assert!(OrderedFrameScheduler::<String>::new(1, 0)
        .unwrap_err()
        .contains("max_inflight"));

    let mut scheduler = OrderedFrameScheduler::new(2, 1).unwrap();
    assert_eq!(scheduler.try_issue(), Some(0));
    assert_eq!(
        scheduler.try_issue(),
        None,
        "one live buffer fills the bound"
    );
    let first = scheduler.complete(0, ok("first")).unwrap();
    assert_eq!(emission_pairs(first), vec![(0, "first".to_string())]);
    assert_eq!(scheduler.try_issue(), Some(1));
    let second = scheduler.complete(1, ok("second")).unwrap();
    assert_eq!(emission_pairs(second), vec![(1, "second".to_string())]);
    scheduler.finish().unwrap();
}

#[test]
fn out_of_order_producers_emit_contiguous_results_without_gaps() {
    let mut scheduler = OrderedFrameScheduler::new(4, 4).unwrap();
    assert_eq!(scheduler.try_issue(), Some(0));
    assert_eq!(scheduler.try_issue(), Some(1));
    assert_eq!(scheduler.try_issue(), Some(2));
    assert_eq!(scheduler.try_issue(), Some(3));

    assert!(scheduler.complete(2, ok("two")).unwrap().is_empty());
    assert!(scheduler.complete(1, ok("one")).unwrap().is_empty());
    let drained = scheduler.complete(0, ok("zero")).unwrap();
    assert_eq!(
        emission_pairs(drained),
        vec![
            (0, "zero".to_string()),
            (1, "one".to_string()),
            (2, "two".to_string())
        ],
        "frames 1 and 2 must wait for missing frame 0, then emit in order"
    );
    assert_eq!(scheduler.next_output(), 3);

    let tail = scheduler.complete(3, ok("three")).unwrap();
    assert_eq!(emission_pairs(tail), vec![(3, "three".to_string())]);
    scheduler.finish().unwrap();
}

#[test]
fn failed_job_is_reported_at_exact_ordered_position_and_stops_output() {
    let mut scheduler = OrderedFrameScheduler::<String>::new(4, 4).unwrap();
    for expected in 0..4 {
        assert_eq!(scheduler.try_issue(), Some(expected));
    }

    assert!(scheduler
        .complete(2, Err("producer exploded".to_string()))
        .unwrap()
        .is_empty());
    assert_eq!(
        scheduler.try_issue(),
        None,
        "new work stops once any producer failure is known"
    );

    let first = scheduler.complete(0, ok("zero")).unwrap();
    assert_eq!(emission_pairs(first), vec![(0, "zero".to_string())]);

    let mut around_failure = scheduler.complete(1, ok("one")).unwrap();
    assert_eq!(around_failure.len(), 2);
    let success = around_failure.remove(0);
    assert_eq!(success.frame(), 1);
    assert_eq!(success.result().as_deref(), Ok("one"));
    let failure = around_failure.remove(0);
    assert_eq!(failure.frame(), 2);
    assert_eq!(
        failure.result().as_ref().map_err(String::as_str),
        Err("producer exploded"),
        "failure must surface exactly after frame 1, before any later frame"
    );

    let late = scheduler.complete(3, ok("three")).unwrap_err();
    assert!(late.contains("already failed"), "unexpected error: {late}");
    let finish = scheduler.finish().unwrap_err();
    assert!(finish.contains("frame 2"), "unexpected error: {finish}");
    assert!(finish.contains("producer exploded"));
}

#[test]
fn unknown_out_of_range_and_duplicate_completions_are_rejected() {
    let mut scheduler = OrderedFrameScheduler::new(2, 2).unwrap();
    assert_eq!(scheduler.try_issue(), Some(0));
    assert_eq!(scheduler.try_issue(), Some(1));

    let outside = scheduler.complete(2, ok("outside")).unwrap_err();
    assert!(
        outside.contains("outside 0..2"),
        "unexpected error: {outside}"
    );
    assert!(scheduler.complete(1, ok("one")).unwrap().is_empty());
    let duplicate = scheduler.complete(1, ok("duplicate")).unwrap_err();
    assert!(duplicate.contains("more than once"));
    assert_eq!(scheduler.in_flight(), 2);
}

#[test]
fn finish_reports_missing_unissued_and_in_flight_results_explicitly() {
    let mut unissued = OrderedFrameScheduler::<String>::new(3, 3).unwrap();
    assert_eq!(unissued.try_issue(), Some(0));
    assert_eq!(
        emission_pairs(unissued.complete(0, ok("zero")).unwrap()),
        vec![(0, "zero".to_string())]
    );
    let missing = unissued.finish().unwrap_err();
    assert!(missing.contains("frame 1"), "unexpected error: {missing}");
    assert!(missing.contains("never issued"));

    let mut pending = OrderedFrameScheduler::<String>::new(2, 2).unwrap();
    assert_eq!(pending.try_issue(), Some(0));
    assert_eq!(pending.try_issue(), Some(1));
    let in_flight = pending.finish().unwrap_err();
    assert!(
        in_flight.contains("frame 0"),
        "unexpected error: {in_flight}"
    );
    assert!(in_flight.contains("still in flight"));
}

fn executor_config(workers: usize, max_inflight: usize) -> ParallelExecutorConfig {
    ParallelExecutorConfig::new(workers, max_inflight).unwrap()
}

#[test]
fn threaded_executor_orders_slow_first_frame_and_counts_completed_buffers() {
    let frame1_done = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicUsize::new(0));
    let observed_started = Arc::new(AtomicUsize::new(0));
    let completion_log = Arc::new(Mutex::new(Vec::new()));

    let render = {
        let frame1_done = Arc::clone(&frame1_done);
        let started = Arc::clone(&started);
        let observed_started = Arc::clone(&observed_started);
        let completion_log = Arc::clone(&completion_log);
        move |frame: u32, _cancellation| {
            started.fetch_add(1, AtomicOrdering::SeqCst);
            if frame == 0 {
                let mut spins = 0_u32;
                while !frame1_done.load(AtomicOrdering::SeqCst) {
                    spins += 1;
                    if spins > 1_000_000 {
                        return Err("test setup: frame 1 did not complete".to_string());
                    }
                    thread::yield_now();
                }
                observed_started
                    .store(started.load(AtomicOrdering::SeqCst), AtomicOrdering::SeqCst);
                completion_log.lock().unwrap().push(0);
            } else {
                if frame == 1 {
                    frame1_done.store(true, AtomicOrdering::SeqCst);
                }
                completion_log.lock().unwrap().push(frame);
            }
            Ok(frame)
        }
    };

    let mut output = Vec::new();
    execute_parallel_frames(
        4,
        executor_config(4, 2),
        CancellationToken::new(),
        render,
        |frame, result| {
            output.push((frame, result.unwrap()));
            Ok::<(), String>(())
        },
    )
    .unwrap();

    assert_eq!(output, vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
    assert_eq!(
        observed_started.load(AtomicOrdering::SeqCst),
        2,
        "frame 1's completed buffer must count against the in-flight cap while frame 0 is slow"
    );
    let log = completion_log.lock().unwrap();
    let position = |frame| {
        log.iter()
            .position(|completed| *completed == frame)
            .unwrap()
    };
    assert!(position(1) < position(0), "frame 1 completes first");
    assert!(
        position(0) < position(2),
        "frame 2 starts only after capacity drains"
    );
    assert!(
        position(0) < position(3),
        "frame 3 starts only after capacity drains"
    );
}

#[test]
fn threaded_executor_recovers_panic_at_exact_ordered_position() {
    let mut output = Vec::new();
    let result = execute_parallel_frames(
        4,
        executor_config(3, 3),
        CancellationToken::new(),
        |frame, _cancellation| {
            if frame == 1 {
                panic!("test panic in frame 1");
            }
            Ok::<u32, String>(frame)
        },
        |frame, result| {
            output.push((frame, result));
            Ok::<(), String>(())
        },
    );

    let error = result.unwrap_err();
    assert!(
        error.contains("frame 1 failed"),
        "unexpected error: {error}"
    );
    assert!(error.contains("panicked"), "unexpected error: {error}");
    assert_eq!(
        output.len(),
        2,
        "no later frame may pass the ordered failure"
    );
    assert_eq!(output[0].0, 0);
    assert_eq!(output[0].1.as_ref().copied(), Ok(0));
    assert_eq!(output[1].0, 1);
    assert!(output[1]
        .1
        .as_ref()
        .unwrap_err()
        .contains("panicked during rendering"));
}

#[test]
fn cancellation_stops_new_issues_after_draining_started_jobs() {
    let cancellation = CancellationToken::new();
    let started = Arc::new(AtomicUsize::new(0));
    let render = {
        let started = Arc::clone(&started);
        move |frame: u32, job_cancellation: CancellationToken| {
            started.fetch_add(1, AtomicOrdering::SeqCst);
            if frame == 1 {
                job_cancellation.cancel();
            }
            Ok(frame)
        }
    };
    let mut output = Vec::new();

    let error = execute_parallel_frames(
        5,
        executor_config(1, 2),
        cancellation,
        render,
        |frame, result| {
            output.push((frame, result.unwrap()));
            Ok::<(), String>(())
        },
    )
    .unwrap_err();

    assert!(error.contains("cancelled"), "unexpected error: {error}");
    assert_eq!(started.load(AtomicOrdering::SeqCst), 2);
    assert_eq!(output, vec![(0, 0), (1, 1)]);
}

#[test]
fn executor_validates_boundaries_and_one_in_flight_serializes_workers() {
    assert!(ParallelExecutorConfig::new(0, 1)
        .unwrap_err()
        .contains("workers"));
    assert!(ParallelExecutorConfig::new(1, 0)
        .unwrap_err()
        .contains("max_inflight"));
    assert!(execute_parallel_frames(
        0,
        executor_config(1, 1),
        CancellationToken::new(),
        |_frame, _cancellation| Ok::<u32, String>(0),
        |_frame, _result| Ok::<(), String>(()),
    )
    .unwrap_err()
    .contains("frame_count"));

    let pre_cancelled = CancellationToken::new();
    pre_cancelled.cancel();
    let pre_started = Arc::new(AtomicUsize::new(0));
    let error = execute_parallel_frames(
        2,
        executor_config(1, 1),
        pre_cancelled,
        {
            let pre_started = Arc::clone(&pre_started);
            move |frame, _cancellation| {
                pre_started.fetch_add(1, AtomicOrdering::SeqCst);
                Ok(frame)
            }
        },
        |_frame, _result| Ok::<(), String>(()),
    )
    .unwrap_err();
    assert!(error.contains("cancelled"), "unexpected error: {error}");
    assert_eq!(pre_started.load(AtomicOrdering::SeqCst), 0);

    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let mut output = Vec::new();
    execute_parallel_frames(
        3,
        executor_config(3, 1),
        CancellationToken::new(),
        {
            let active = Arc::clone(&active);
            let max_active = Arc::clone(&max_active);
            move |frame, _cancellation| {
                let current = active.fetch_add(1, AtomicOrdering::SeqCst) + 1;
                max_active.fetch_max(current, AtomicOrdering::SeqCst);
                thread::yield_now();
                active.fetch_sub(1, AtomicOrdering::SeqCst);
                Ok(frame)
            }
        },
        |frame, result| {
            output.push((frame, result.unwrap()));
            Ok::<(), String>(())
        },
    )
    .unwrap();

    assert_eq!(max_active.load(AtomicOrdering::SeqCst), 1);
    assert_eq!(output, vec![(0, 0), (1, 1), (2, 2)]);
}

#[test]
fn sink_panic_unwinds_instead_of_blocking_worker_shutdown() {
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = execute_parallel_frames(
            2,
            executor_config(2, 2),
            CancellationToken::new(),
            |frame, _cancellation| Ok::<u32, String>(frame),
            |frame, _result| {
                if frame == 0 {
                    panic!("test panic in ordered sink");
                }
                Ok::<(), String>(())
            },
        );
    }));

    assert!(panic.is_err(), "sink panic must propagate to the caller");
}
