use flash_render::geometry::{
    shape_debug_overlay, transformed_dirty_region, AffineTransform, DirtyRegion, FloatRect,
    GroupTransformContext, Rect,
};

const INVARIANT_SEED: u64 = 0x6a09_e667_f3bc_c909;
const TRANSFORM_CASES: usize = 2048;
const INTERSECTION_CASES: usize = 1024;
const GROUP_CASES: usize = 2048;
const ENDPOINT_CASES: usize = 512;

struct SeededRng(u64);

impl SeededRng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / 9007199254740992.0
    }

    fn range(&mut self, min: f64, max: f64) -> f64 {
        min + (max - min) * self.unit()
    }

    fn integer(&mut self, min: i32, max: i32) -> i32 {
        let width = i64::from(max) - i64::from(min) + 1;
        min + (self.next_u64() % width as u64) as i32
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn random_rect(rng: &mut SeededRng) -> Rect {
    rect(
        rng.integer(-512, 512),
        rng.integer(-512, 512),
        rng.integer(0, 64) as u32,
        rng.integer(0, 64) as u32,
    )
}

fn random_small_rect(rng: &mut SeededRng) -> Rect {
    rect(
        rng.integer(-8, 8),
        rng.integer(-8, 8),
        rng.integer(0, 10) as u32,
        rng.integer(0, 10) as u32,
    )
}

fn random_float_rect(rng: &mut SeededRng) -> FloatRect {
    FloatRect::new(
        rng.range(-8.0, 8.0),
        rng.range(-8.0, 8.0),
        rng.range(0.0, 8.0),
        rng.range(0.0, 8.0),
    )
    .unwrap()
}

fn random_transform(rng: &mut SeededRng) -> AffineTransform {
    match rng.integer(0, 3) {
        0 => AffineTransform::rotation(
            rng.range(-2.0 * std::f64::consts::PI, 2.0 * std::f64::consts::PI),
        )
        .unwrap(),
        1 => AffineTransform::scaling(rng.range(-3.0, 3.0), rng.range(-3.0, 3.0)).unwrap(),
        2 => AffineTransform::translation(rng.range(-64.0, 64.0), rng.range(-64.0, 64.0)).unwrap(),
        _ => AffineTransform::new(
            rng.range(-3.0, 3.0),
            rng.range(-3.0, 3.0),
            rng.range(-3.0, 3.0),
            rng.range(-3.0, 3.0),
            rng.range(-64.0, 64.0),
            rng.range(-64.0, 64.0),
        )
        .unwrap(),
    }
}

fn manual_point(transform: &AffineTransform, x: f64, y: f64) -> (f64, f64) {
    (
        transform.a * x + transform.c * y + transform.e,
        transform.b * x + transform.d * y + transform.f,
    )
}

fn manual_compose(first: &AffineTransform, next: &AffineTransform) -> AffineTransform {
    AffineTransform::new(
        next.a * first.a + next.c * first.b,
        next.b * first.a + next.d * first.b,
        next.a * first.c + next.c * first.d,
        next.b * first.c + next.d * first.d,
        next.a * first.e + next.c * first.f + next.e,
        next.b * first.e + next.d * first.f + next.f,
    )
    .unwrap()
}

fn manual_bounds(x0: f64, y0: f64, x1: f64, y1: f64, transform: &AffineTransform) -> Rect {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let (x, y) = manual_point(transform, x, y);
        assert!(x.is_finite() && y.is_finite());
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    Rect {
        x: min_x.floor() as i32,
        y: min_y.floor() as i32,
        width: (max_x.ceil() - min_x.floor()) as u32,
        height: (max_y.ceil() - min_y.floor()) as u32,
    }
}

fn rect_contains_point(rect: &Rect, x: i64, y: i64) -> bool {
    x >= i64::from(rect.x) && x < rect.end_x() && y >= i64::from(rect.y) && y < rect.end_y()
}

fn assert_region_covers_small_rect(region: &DirtyRegion, bounds: Rect, context: &str) {
    assert!(bounds.end_x() - i64::from(bounds.x) <= 256);
    assert!(bounds.end_y() - i64::from(bounds.y) <= 256);
    for y in i64::from(bounds.y)..bounds.end_y() {
        for x in i64::from(bounds.x)..bounds.end_x() {
            assert!(
                region.contains_point(x as i32, y as i32),
                "seed {INVARIANT_SEED:#x}: {context} misses ({x}, {y}) in {bounds:?}"
            );
        }
    }
}

#[test]
fn seeded_transform_bounds_cover_corner_extrema_and_inverse_roundtrips() {
    let mut rng = SeededRng(INVARIANT_SEED);
    for case in 0..TRANSFORM_CASES {
        let rect = random_rect(&mut rng);
        let transform = random_transform(&mut rng);
        let x0 = f64::from(rect.x);
        let y0 = f64::from(rect.y);
        let x1 = rect.end_x() as f64;
        let y1 = rect.end_y() as f64;
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let transformed: Vec<_> = corners
            .iter()
            .map(|(x, y)| manual_point(&transform, *x, *y))
            .collect();

        if transformed
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite())
        {
            let min_x = transformed
                .iter()
                .map(|point| point.0)
                .fold(f64::INFINITY, f64::min);
            let min_y = transformed
                .iter()
                .map(|point| point.1)
                .fold(f64::INFINITY, f64::min);
            let max_x = transformed
                .iter()
                .map(|point| point.0)
                .fold(f64::NEG_INFINITY, f64::max);
            let max_y = transformed
                .iter()
                .map(|point| point.1)
                .fold(f64::NEG_INFINITY, f64::max);
            let representable = min_x.floor() >= f64::from(i32::MIN)
                && min_x.floor() <= f64::from(i32::MAX)
                && min_y.floor() >= f64::from(i32::MIN)
                && min_y.floor() <= f64::from(i32::MAX)
                && max_x.ceil() - min_x.floor() <= f64::from(u32::MAX)
                && max_y.ceil() - min_y.floor() <= f64::from(u32::MAX);
            if representable {
                let bounds = rect.transformed_bounds(&transform).unwrap_or_else(|error| {
                    panic!(
                        "seed {INVARIANT_SEED:#x} case {case}: bounds failed for {rect:?} {transform:?}: {error}"
                    )
                });
                assert_eq!(bounds, manual_bounds(x0, y0, x1, y1, &transform));
                for (tx, ty) in transformed {
                    assert!(tx >= f64::from(bounds.x) && tx <= bounds.end_x() as f64);
                    assert!(ty >= f64::from(bounds.y) && ty <= bounds.end_y() as f64);
                }
            } else {
                assert!(rect.transformed_bounds(&transform).is_err());
            }
        } else {
            assert!(rect.transformed_bounds(&transform).is_err());
        }

        let determinant = transform.determinant();
        if determinant.is_finite() && determinant.abs() >= 0.01 {
            let inverse = transform.inverse().unwrap_or_else(|error| {
                panic!(
                    "seed {INVARIANT_SEED:#x} case {case}: inverse failed for {transform:?}: {error}"
                )
            });
            for (x, y) in corners {
                let (tx, ty) = manual_point(&transform, x, y);
                if !tx.is_finite() || !ty.is_finite() {
                    continue;
                }
                let (rx, ry) = manual_point(&inverse, tx, ty);
                let tolerance = 2e-8 * (1.0 + x.abs() + y.abs() + tx.abs() + ty.abs());
                assert!(
                    (rx - x).abs() <= tolerance && (ry - y).abs() <= tolerance,
                    "seed {INVARIANT_SEED:#x} case {case}: inverse roundtrip ({x}, {y}) -> ({tx}, {ty}) -> ({rx}, {ry}) for {transform:?}"
                );
            }
        }
    }
}

#[test]
fn seeded_rectangle_intersections_match_bruteforce_pixel_sets() {
    let mut rng = SeededRng(INVARIANT_SEED ^ 0x9e37_79b9_7f4a_7c15);
    for case in 0..INTERSECTION_CASES {
        let first = random_small_rect(&mut rng);
        let second = random_small_rect(&mut rng);
        let actual = first.intersection(&second);
        assert_eq!(actual, second.intersection(&first));

        let start_x = i64::from(first.x).max(i64::from(second.x));
        let start_y = i64::from(first.y).max(i64::from(second.y));
        let end_x = first.end_x().min(second.end_x());
        let end_y = first.end_y().min(second.end_y());
        if first.is_empty() || second.is_empty() || end_x <= start_x || end_y <= start_y {
            assert_eq!(actual, None, "seed {INVARIANT_SEED:#x} case {case}");
        } else {
            let expected = rect(
                start_x as i32,
                start_y as i32,
                (end_x - start_x) as u32,
                (end_y - start_y) as u32,
            );
            assert_eq!(actual, Some(expected));
            for y in start_y - 1..=end_y {
                for x in start_x - 1..=end_x {
                    let expected_covered =
                        rect_contains_point(&first, x, y) && rect_contains_point(&second, x, y);
                    let actual_covered =
                        actual.is_some_and(|clipped| rect_contains_point(&clipped, x, y));
                    assert_eq!(
                        actual_covered, expected_covered,
                        "seed {INVARIANT_SEED:#x} case {case}: pixel ({x}, {y}) first {first:?} second {second:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn seeded_nested_group_clips_match_composed_transforms_and_viewport() {
    let mut rng = SeededRng(INVARIANT_SEED ^ 0x243f_6a88_85a3_08d3);
    for case in 0..GROUP_CASES {
        let root_width = rng.integer(0, 64) as u32;
        let root_height = rng.integer(0, 64) as u32;
        let root = GroupTransformContext::root(root_width, root_height);

        let outer_x = rng.range(-32.0, 32.0);
        let outer_y = rng.range(-32.0, 32.0);
        let outer_width = rng.range(0.0, 32.0);
        let outer_height = rng.range(0.0, 32.0);
        let outer_transform = random_transform(&mut rng);
        let use_outer_transform = rng.integer(0, 1) == 1;
        let outer = root
            .enter_group(
                outer_x,
                outer_y,
                outer_width,
                outer_height,
                use_outer_transform.then_some(&outer_transform),
            )
            .unwrap_or_else(|error| {
                panic!("seed {INVARIANT_SEED:#x} case {case}: outer enter_group failed: {error}")
            });

        let inner_x = rng.range(-16.0, 16.0);
        let inner_y = rng.range(-16.0, 16.0);
        let inner_width = rng.range(0.0, 16.0);
        let inner_height = rng.range(0.0, 16.0);
        let inner_transform = random_transform(&mut rng);
        let use_inner_transform = rng.integer(0, 1) == 1;
        let inner = outer
            .enter_group(
                inner_x,
                inner_y,
                inner_width,
                inner_height,
                use_inner_transform.then_some(&inner_transform),
            )
            .unwrap_or_else(|error| {
                panic!("seed {INVARIANT_SEED:#x} case {case}: inner enter_group failed: {error}")
            });

        let outer_translation = AffineTransform::translation(outer_x, outer_y).unwrap();
        let expected_outer = if use_outer_transform {
            manual_compose(&outer_transform, &outer_translation)
        } else {
            outer_translation
        };
        assert_eq!(outer.local_to_root(), &expected_outer);

        let inner_translation = AffineTransform::translation(inner_x, inner_y).unwrap();
        let expected_inner_to_outer = if use_inner_transform {
            manual_compose(&inner_transform, &inner_translation)
        } else {
            inner_translation
        };
        let expected_inner_to_root = manual_compose(&expected_inner_to_outer, &expected_outer);
        assert_eq!(inner.local_to_root(), &expected_inner_to_root);

        let root_clip = if root_width == 0 || root_height == 0 {
            None
        } else {
            Some(rect(0, 0, root_width, root_height))
        };
        let outer_clip_shape = FloatRect::new(0.0, 0.0, outer_width, outer_height).unwrap();
        let outer_clip = if outer_clip_shape.is_empty() {
            None
        } else {
            let transformed = manual_bounds(
                outer_clip_shape.x,
                outer_clip_shape.y,
                outer_clip_shape.end_x(),
                outer_clip_shape.end_y(),
                &expected_outer,
            );
            root_clip.and_then(|clip| clip.intersection(&transformed))
        };
        assert_eq!(
            outer.clip(),
            outer_clip,
            "seed {INVARIANT_SEED:#x} case {case}: outer clip mismatch"
        );

        let inner_clip_shape = FloatRect::new(0.0, 0.0, inner_width, inner_height).unwrap();
        let inner_clip = if inner_clip_shape.is_empty() {
            None
        } else {
            let transformed = manual_bounds(
                inner_clip_shape.x,
                inner_clip_shape.y,
                inner_clip_shape.end_x(),
                inner_clip_shape.end_y(),
                &expected_inner_to_root,
            );
            outer_clip.and_then(|clip| clip.intersection(&transformed))
        };
        assert_eq!(
            inner.clip(),
            inner_clip,
            "seed {INVARIANT_SEED:#x} case {case}: inner clip mismatch"
        );

        let child = random_float_rect(&mut rng);
        let child_bounds = inner.child_bounds(&child).unwrap();
        let unclipped = if child.is_empty() {
            None
        } else {
            Some(manual_bounds(
                child.x,
                child.y,
                child.end_x(),
                child.end_y(),
                &expected_inner_to_root,
            ))
        };
        let expected = match (unclipped, inner_clip) {
            (Some(bounds), Some(clip)) => bounds.intersection(&clip),
            _ => None,
        };
        assert_eq!(
            child_bounds, expected,
            "seed {INVARIANT_SEED:#x} case {case}: child clip mismatch child={child:?}"
        );
        if let Some(bounds) = child_bounds {
            assert!(rect_contains_point(
                &Rect {
                    x: 0,
                    y: 0,
                    width: root_width,
                    height: root_height,
                },
                i64::from(bounds.x),
                i64::from(bounds.y)
            ));
            assert!(bounds.end_x() <= i64::from(root_width));
            assert!(bounds.end_y() <= i64::from(root_height));
        }
    }
}

#[test]
fn seeded_dirty_regions_and_overlay_bounds_cover_transformed_endpoints() {
    let mut rng = SeededRng(INVARIANT_SEED ^ 0x4528_21e6_38d0_1377);
    for case in 0..ENDPOINT_CASES {
        let previous = random_float_rect(&mut rng);
        let current = random_float_rect(&mut rng);
        let before_transform = random_transform(&mut rng);
        let after_transform = random_transform(&mut rng);
        let region = transformed_dirty_region(
            &previous,
            &current,
            &before_transform,
            &after_transform,
        )
        .unwrap_or_else(|error| {
            panic!(
                "seed {INVARIANT_SEED:#x} case {case}: dirty region failed for {previous:?} {current:?}: {error}"
            )
        });

        for (shape, transform, label) in [
            (previous, before_transform, "previous"),
            (current, after_transform, "current"),
        ] {
            if shape.is_empty() {
                continue;
            }
            let bounds = shape.transformed_bounds(&transform).unwrap();
            assert_region_covers_small_rect(
                &region,
                bounds,
                &format!("case {case} {label} shape {shape:?} transform {transform:?}"),
            );

            let overlay = shape_debug_overlay(&shape, &transform).unwrap();
            assert_eq!(overlay.bounds, Some(bounds));
            let min_x = overlay
                .outline
                .iter()
                .map(|point| point.x)
                .fold(f64::INFINITY, f64::min);
            let max_x = overlay
                .outline
                .iter()
                .map(|point| point.x)
                .fold(f64::NEG_INFINITY, f64::max);
            let min_y = overlay
                .outline
                .iter()
                .map(|point| point.y)
                .fold(f64::INFINITY, f64::min);
            let max_y = overlay
                .outline
                .iter()
                .map(|point| point.y)
                .fold(f64::NEG_INFINITY, f64::max);
            assert_eq!(bounds.x, min_x.floor() as i32);
            assert_eq!(bounds.y, min_y.floor() as i32);
            assert_eq!(bounds.end_x(), max_x.ceil() as i64);
            assert_eq!(bounds.end_y(), max_y.ceil() as i64);
        }

        let viewport_width = rng.integer(0, 64) as u32;
        let viewport_height = rng.integer(0, 64) as u32;
        let clipped = region.intersect_viewport(viewport_width, viewport_height);
        for guide in clipped.rects() {
            assert!(i64::from(guide.x) >= 0);
            assert!(i64::from(guide.y) >= 0);
            assert!(guide.end_x() <= i64::from(viewport_width));
            assert!(guide.end_y() <= i64::from(viewport_height));
        }
    }
}
