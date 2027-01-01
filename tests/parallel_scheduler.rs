use flash_render::parallel::OrderedFrameScheduler;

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
