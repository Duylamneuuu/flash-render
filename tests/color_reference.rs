use flash_render::color::{
    linear_to_srgb_u8, premultiply_alpha, srgb_u8_to_linear, unpremultiply_alpha,
};

fn reference_premultiply_channel(channel: u8, alpha: u8) -> u8 {
    ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8
}

fn reference_unpremultiply_channel(channel: u8, alpha: u8) -> u8 {
    ((u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha)) as u8
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn reference_fixtures_lock_premultiplied_representations() {
    for (straight, premultiplied, round_tripped) in [
        // Opaque near-black remains bit-exact.
        ([1, 2, 3, 255], [1, 2, 3, 255], [1, 2, 3, 255]),
        // Fully transparent input becomes canonical transparent black.
        ([200, 100, 50, 0], [0, 0, 0, 0], [0, 0, 0, 0]),
        ([0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]),
        // Alpha-one midpoint quantization is the documented worst case.
        ([127, 0, 0, 1], [0, 0, 0, 1], [0, 0, 0, 1]),
        ([128, 0, 0, 1], [1, 0, 0, 1], [255, 0, 0, 1]),
        // Half-alpha reference remains exact.
        ([128, 64, 255, 128], [64, 32, 128, 128], [128, 64, 255, 128]),
    ] {
        let actual = premultiply_alpha(straight);
        assert_eq!(actual, premultiplied, "premultiply {straight:?}");
        assert_eq!(
            unpremultiply_alpha(actual).unwrap(),
            round_tripped,
            "round trip {straight:?}"
        );
    }
}

#[test]
fn exhaustive_channel_alpha_grid_has_worst_round_trip_error_127() {
    let mut worst = 0u8;
    let mut worst_cases = Vec::new();
    for alpha in 1u8..=255 {
        for channel in 0u8..=255 {
            let premultiplied = reference_premultiply_channel(channel, alpha);
            assert_eq!(
                premultiply_alpha([channel, 0, 0, alpha]),
                [premultiplied, 0, 0, alpha],
                "premultiplied reference mismatch at channel {channel} alpha {alpha}"
            );
            let round_tripped = reference_unpremultiply_channel(premultiplied, alpha);
            let error = round_tripped.abs_diff(channel);
            if error > worst {
                worst = error;
                worst_cases.clear();
            }
            if error == worst {
                worst_cases.push((channel, alpha, premultiplied, round_tripped));
            }
        }
    }

    assert_eq!(worst, 127);
    assert!(worst_cases.contains(&(127, 1, 0, 0)));
    assert!(worst_cases.contains(&(128, 1, 1, 255)));
}

#[test]
fn opaque_and_transparent_endpoint_grids_are_exact() {
    for channel in 0u8..=255 {
        let opaque = [channel, channel, channel, 255];
        assert_eq!(
            unpremultiply_alpha(premultiply_alpha(opaque)).unwrap(),
            opaque,
            "opaque channel {channel}"
        );
    }
    for rgb in [[0, 0, 0], [1, 2, 3], [255, 255, 255]] {
        let transparent = [rgb[0], rgb[1], rgb[2], 0];
        assert_eq!(premultiply_alpha(transparent), [0, 0, 0, 0]);
    }
}

#[test]
fn near_black_srgb_reference_values_are_locked() {
    for (code, linear) in [
        (0, 0.0),
        (1, 0.0003035269835488375),
        (2, 0.000607053967097675),
        (3, 0.0009105809506465125),
        (10, 0.003035269835488375),
        (11, 0.003346535763899161),
    ] {
        assert_close(srgb_u8_to_linear(code), linear);
        assert_eq!(linear_to_srgb_u8(linear).unwrap(), code);
    }
}
