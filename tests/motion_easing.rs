use flash_render::motion::{CubicBezierEasing, Easing, StepPosition, SteppedEasing};

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn jump_end_steps_are_right_continuous_at_duplicate_jump_times() {
    let steps = SteppedEasing::new(2, StepPosition::JumpEnd).unwrap();
    for (time, expected) in [
        (0.0, 0.0),
        (0.25, 0.0),
        (0.5, 0.5),
        (0.75, 0.5),
        (0.999999, 0.5),
        (1.0, 1.0),
    ] {
        assert_eq!(steps.sample01(time).unwrap(), expected);
    }
}

#[test]
fn jump_start_steps_jump_at_time_zero_and_interior_boundaries() {
    let steps = SteppedEasing::new(2, StepPosition::JumpStart).unwrap();
    for (time, expected) in [(0.0, 0.5), (0.25, 0.5), (0.5, 1.0), (0.75, 1.0), (1.0, 1.0)] {
        assert_eq!(steps.sample01(time).unwrap(), expected);
    }

    let one = SteppedEasing::new(1, StepPosition::JumpStart).unwrap();
    assert_eq!(one.sample01(0.0).unwrap(), 1.0);
}

#[test]
fn stepped_easing_rejects_zero_steps_and_invalid_times() {
    assert!(SteppedEasing::new(0, StepPosition::JumpEnd).is_err());
    let steps = SteppedEasing::new(3, StepPosition::JumpEnd).unwrap();
    for time in [-0.001, 1.001, f64::NAN, f64::INFINITY] {
        assert!(steps.sample01(time).is_err(), "time {time} must fail");
    }
}

#[test]
fn cubic_smoothstep_has_flat_tangents_and_reference_values() {
    let curve = CubicBezierEasing::new(1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0).unwrap();
    for (time, expected) in [
        (0.0, 0.0),
        (0.25, 0.15625),
        (0.5, 0.5),
        (0.75, 0.84375),
        (1.0, 1.0),
    ] {
        assert_close(curve.sample01(time).unwrap(), expected);
    }

    let delta = 1e-6;
    let start_slope = curve.sample01(delta).unwrap() / delta;
    let end_slope = (1.0 - curve.sample01(1.0 - delta).unwrap()) / delta;
    assert!(start_slope < 0.01, "start tangent not flat: {start_slope}");
    assert!(end_slope < 0.01, "end tangent not flat: {end_slope}");
}

#[test]
fn cubic_inverse_matches_common_curve_reference_values() {
    let curve = CubicBezierEasing::new(0.25, 0.1, 0.25, 1.0).unwrap();
    for (time, expected) in [
        (0.2, 0.2952443342678225),
        (0.5, 0.802403387584857),
        (0.8, 0.9756253556235667),
    ] {
        assert_close(curve.sample01(time).unwrap(), expected);
    }
}

#[test]
fn cubic_flat_time_control_boundary_uses_deterministic_inverse() {
    let curve = CubicBezierEasing::new(0.0, 0.2, 0.0, 0.8).unwrap();
    assert_close(curve.sample01(0.125).unwrap(), 0.5);
    assert_close(curve.sample01(0.5).unwrap(), 0.8321729455273837);
}

#[test]
fn cubic_rejects_nonmonotonic_time_controls_and_invalid_input() {
    for controls in [
        (-0.001, 0.0, 0.5, 1.0),
        (1.001, 0.0, 0.5, 1.0),
        (0.5, 0.0, -0.001, 1.0),
        (0.5, 0.0, 1.001, 1.0),
        (f64::NAN, 0.0, 0.5, 1.0),
    ] {
        assert!(
            CubicBezierEasing::new(controls.0, controls.1, controls.2, controls.3).is_err(),
            "controls {controls:?} must fail"
        );
    }
    assert!(CubicBezierEasing::new(0.5, f64::NAN, 0.5, 1.0).is_err());

    let curve = CubicBezierEasing::new(0.25, 0.1, 0.25, 1.0).unwrap();
    for time in [-0.001, 1.001, f64::NAN] {
        assert!(curve.sample01(time).is_err(), "time {time} must fail");
    }
}

#[test]
fn step_boundaries_survive_product_rounding_at_exact_and_neighbor_times() {
    let end = SteppedEasing::new(22, StepPosition::JumpEnd).unwrap();
    let start = SteppedEasing::new(22, StepPosition::JumpStart).unwrap();
    let exact: f64 = 15.0 / 22.0;
    let below = f64::from_bits(exact.to_bits() - 1);
    assert_close(end.sample01(exact).unwrap(), 15.0 / 22.0);
    assert_close(start.sample01(exact).unwrap(), 16.0 / 22.0);
    assert_close(end.sample01(below).unwrap(), 14.0 / 22.0);
    assert_close(start.sample01(below).unwrap(), 15.0 / 22.0);

    let end6 = SteppedEasing::new(6, StepPosition::JumpEnd).unwrap();
    let start6 = SteppedEasing::new(6, StepPosition::JumpStart).unwrap();
    let exact6 = 5.0 / 6.0;
    let below6 = 0.8333333333333333;
    assert!(below6 < exact6);
    assert_close(end6.sample01(exact6).unwrap(), 5.0 / 6.0);
    assert_close(start6.sample01(exact6).unwrap(), 1.0);
    assert_close(end6.sample01(below6).unwrap(), 4.0 / 6.0);
    assert_close(start6.sample01(below6).unwrap(), 5.0 / 6.0);
}

#[test]
fn cubic_stationary_midpoint_uses_exact_centered_inverse() {
    let curve = CubicBezierEasing::new(1.0, 1.0 / 3.0, 0.0, 2.0 / 3.0).unwrap();
    assert_eq!(curve.sample01(0.5).unwrap(), 0.5);
    assert_close(curve.sample01(0.500000000001).unwrap(), 0.5000629955879643);
}

#[test]
fn cubic_inverse_stays_accurate_near_flat_horizontal_tangent() {
    let curve = CubicBezierEasing::new(1.0, 1.0 / 3.0, 1e-10, 2.0 / 3.0).unwrap();
    for (time, expected) in [
        (0.001, 0.0003335558027988262),
        (0.5, 0.49978917142283796),
        (0.999, 0.9996664441971677),
    ] {
        assert_close(curve.sample01(time).unwrap(), expected);
    }
}

#[test]
fn easing_enum_dispatches_linear_stepped_and_cubic_curves() {
    assert_eq!(Easing::Linear.sample01(0.25).unwrap(), 0.25);
    let stepped = Easing::Stepped(SteppedEasing::new(2, StepPosition::JumpEnd).unwrap());
    assert_eq!(stepped.sample01(0.25).unwrap(), 0.0);
    let cubic =
        Easing::CubicBezier(CubicBezierEasing::new(1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0).unwrap());
    assert_close(cubic.sample01(0.5).unwrap(), 0.5);
}
