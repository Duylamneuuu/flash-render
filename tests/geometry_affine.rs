use flash_render::geometry::{AffineTransform, Rect};

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn inverse_round_trips_points_for_a_mixed_affine_matrix() {
    let transform = AffineTransform::new(2.0, 0.5, -0.25, 1.5, 7.0, -3.0).unwrap();
    let inverse = transform.inverse().unwrap();
    for (x, y) in [(-20.5, 3.25), (0.0, 0.0), (123.0, -87.0)] {
        let (tx, ty) = transform.transform_point(x, y).unwrap();
        let (rx, ry) = inverse.transform_point(tx, ty).unwrap();
        assert_close(rx, x);
        assert_close(ry, y);
    }
}

#[test]
fn composition_applies_transforms_in_order_and_inverse_composes_to_identity() {
    let translate = AffineTransform::translation(5.0, -7.0).unwrap();
    let scale = AffineTransform::scaling(2.0, 3.0).unwrap();
    let combined = translate.then(&scale).unwrap();
    assert_eq!(combined.transform_point(2.0, 3.0).unwrap(), (14.0, -12.0));

    let inverse = combined.inverse().unwrap();
    let identity = combined.then(&inverse).unwrap();
    for (actual, expected) in [
        (identity.a, 1.0),
        (identity.b, 0.0),
        (identity.c, 0.0),
        (identity.d, 1.0),
        (identity.e, 0.0),
        (identity.f, 0.0),
    ] {
        assert_close(actual, expected);
    }
}

#[test]
fn axis_aligned_bounds_and_inverse_bounds_round_trip_exactly() {
    let rect = Rect {
        x: 2,
        y: 3,
        width: 4,
        height: 5,
    };
    let transform = AffineTransform::new(2.0, 0.0, 0.0, 4.0, 5.0, -7.0).unwrap();
    let forward = rect.transformed_bounds(&transform).unwrap();
    assert_eq!(
        forward,
        Rect {
            x: 9,
            y: 5,
            width: 8,
            height: 20,
        }
    );
    let inverse = transform.inverse().unwrap();
    assert_eq!(forward.transformed_bounds(&inverse).unwrap(), rect);
}

#[test]
fn sheared_and_fractionally_translated_bounds_expand_conservatively() {
    let rect = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
    };
    let shear = AffineTransform::new(1.0, 0.0, 0.5, 1.0, 0.0, 0.0).unwrap();
    assert_eq!(
        rect.transformed_bounds(&shear).unwrap(),
        Rect {
            x: 0,
            y: 0,
            width: 3,
            height: 2,
        }
    );

    let translated = AffineTransform::translation(-2.25, 3.75).unwrap();
    assert_eq!(
        rect.transformed_bounds(&translated).unwrap(),
        Rect {
            x: -3,
            y: 3,
            width: 3,
            height: 3,
        }
    );
}

#[test]
fn quarter_turn_bounds_keep_exact_negative_origin_and_swapped_dimensions() {
    let rect = Rect {
        x: 2,
        y: 3,
        width: 4,
        height: 5,
    };
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();
    assert_eq!(
        rect.transformed_bounds(&rotate).unwrap(),
        Rect {
            x: 3,
            y: -6,
            width: 5,
            height: 4,
        }
    );
}

#[test]
fn positive_quarter_turn_moves_positive_x_toward_negative_y() {
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();
    assert_eq!(rotate.transform_point(1.0, 0.0).unwrap(), (0.0, -1.0));
}

#[test]
fn exact_fractional_edges_inside_roundoff_tolerance_keep_coverage() {
    let epsilon = f64::powi(2.0, -29);
    let rect = Rect {
        x: 4096,
        y: 0,
        width: 2,
        height: 1,
    };
    let translated = AffineTransform::translation(epsilon, 0.0).unwrap();
    assert_eq!(
        rect.transformed_bounds(&translated).unwrap(),
        Rect {
            x: 4096,
            y: 0,
            width: 3,
            height: 1,
        }
    );
}

#[test]
fn near_quarter_angle_with_integral_rounded_quotient_is_not_snapped() {
    let radians = 26.70353755551324;
    assert_eq!(
        radians / std::f64::consts::FRAC_PI_2,
        17.0,
        "fixture must exercise integer quotient roundoff"
    );
    let rect = Rect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    let rotated = AffineTransform::rotation(radians).unwrap();
    let bounds = rect.transformed_bounds(&rotated).unwrap();
    assert!(
        bounds.width >= 2 && bounds.height >= 2,
        "near-quarter rotation must keep both touched rows and columns: {bounds:?}"
    );
}

#[test]
fn singular_or_unrepresentable_transforms_return_explicit_errors() {
    for transform in [
        AffineTransform::scaling(0.0, 1.0).unwrap(),
        AffineTransform::new(1.0, 2.0, 2.0, 4.0, 0.0, 0.0).unwrap(),
    ] {
        let error = transform.inverse().unwrap_err();
        assert!(
            error.contains("singular"),
            "expected singular error, got {error}"
        );
    }

    let huge = AffineTransform::new(f64::MAX, 0.0, 0.0, f64::MAX, 0.0, 0.0).unwrap();
    assert!(huge.inverse().unwrap_err().contains("not finite"));
    assert!(AffineTransform::new(f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0).is_err());
    assert!(AffineTransform::rotation(f64::INFINITY).is_err());
}

#[test]
fn rejects_nonfinite_points_and_bounds_outside_rectangle_representations() {
    let identity = AffineTransform::IDENTITY;
    assert!(identity.transform_point(f64::NAN, 0.0).is_err());
    assert!(identity.transform_point(0.0, f64::INFINITY).is_err());

    let rect = Rect {
        x: 0,
        y: 0,
        width: 3,
        height: 2,
    };
    let too_wide = AffineTransform::scaling(1e12, 1.0).unwrap();
    assert!(rect.transformed_bounds(&too_wide).is_err());

    let overflow_point = AffineTransform::scaling(f64::MAX, 1.0).unwrap();
    assert!(rect.transformed_bounds(&overflow_point).is_err());
}

#[test]
fn identity_preserves_extreme_representable_rectangle_bounds() {
    let rect = Rect {
        x: i32::MIN,
        y: i32::MAX - 10,
        width: u32::MAX,
        height: 10,
    };
    assert_eq!(
        rect.transformed_bounds(&AffineTransform::IDENTITY).unwrap(),
        rect
    );
}
