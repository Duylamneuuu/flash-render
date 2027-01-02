use flash_render::color::{sample_ramp, RampTable, MAX_RAMP_TABLE_RESOLUTION};

const TRANSPARENT_BLACK: [u8; 4] = [0, 0, 0, 0];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn endpoints_and_finite_outside_positions_match_scalar_clamping() {
    let stops = [(0.2, BLACK), (0.8, WHITE)];
    let table = RampTable::new(&stops, 32).unwrap();
    for position in [-1.0, 0.0, 0.2] {
        assert_eq!(
            table.sample(position).unwrap(),
            BLACK,
            "position {position}"
        );
    }
    for position in [0.8, 1.0, 2.0] {
        assert_eq!(
            table.sample(position).unwrap(),
            WHITE,
            "position {position}"
        );
    }
}

#[test]
fn nearest_table_policy_uses_upper_entry_at_exact_halfway_ties() {
    let stops = [(0.0, TRANSPARENT_BLACK), (1.0, WHITE)];
    let table = RampTable::new(&stops, 2).unwrap();
    let exact_tie: f64 = 0.25;
    let below_tie = f64::from_bits(exact_tie.to_bits() - 1);

    assert_eq!(table.sample(exact_tie).unwrap(), table.entries()[1]);
    assert_eq!(table.sample(below_tie).unwrap(), table.entries()[0]);
    assert_eq!(table.sample(0.5).unwrap(), table.entries()[1]);
    assert_eq!(table.sample(1.0).unwrap(), table.entries()[2]);
}

#[test]
fn binary_input_closest_to_lower_entry_does_not_use_rounded_midpoint() {
    let stops = [(0.0, TRANSPARENT_BLACK), (1.0, WHITE)];
    let table = RampTable::new(&stops, 5).unwrap();
    // The exact binary value of 0.3_f64 is slightly closer to entry 1 at 0.2
    // than entry 2 at 0.4, even though a rounded decimal midpoint suggests a tie.
    assert_eq!(table.sample(0.3).unwrap(), table.entries()[1]);
}

#[test]
fn exact_representable_nodes_do_not_drift_to_neighbors() {
    let stops = [(0.0, TRANSPARENT_BLACK), (1.0, WHITE)];
    let resolution = 22;
    let table = RampTable::new(&stops, resolution).unwrap();
    for index in [1, 15, 21] {
        let position = index as f64 / resolution as f64;
        assert_eq!(
            table.sample(position).unwrap(),
            table.entries()[index],
            "node {index}"
        );
    }
}

#[test]
fn resolution_bounds_invalid_stops_and_sample_positions_are_errors() {
    let stops = [(0.0, BLACK), (1.0, WHITE)];
    assert!(RampTable::new(&stops, 0).is_err());
    assert!(RampTable::new(&stops, MAX_RAMP_TABLE_RESOLUTION + 1).is_err());
    assert!(RampTable::new(&[(0.0, BLACK)], 8).is_err());
    assert!(RampTable::new(&[(0.5, BLACK), (0.5, WHITE)], 8).is_err());

    let table = RampTable::new(&stops, 8).unwrap();
    for position in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            table.sample(position).is_err(),
            "position {position} must fail"
        );
    }
}

#[test]
fn bounded_table_reports_entry_bytes_and_resolution() {
    let stops = [(0.0, BLACK), (1.0, WHITE)];
    let table = RampTable::new(&stops, 128).unwrap();
    assert_eq!(table.resolution(), 128);
    assert_eq!(table.entries().len(), 129);
    assert_eq!(table.table_bytes(), 129 * 4);
}

#[test]
fn measured_largest_channel_error_against_scalar_reference_is_stable() {
    let stops = [
        (0.0, [0, 0, 0, 0]),
        (0.37, [255, 32, 64, 128]),
        (1.0, [0, 32, 255, 255]),
    ];
    let table = RampTable::new(&stops, 1024).unwrap();
    let probes = 4096;
    let mut largest = 0u8;
    let mut largest_position = 0.0;
    for index in 0..=probes {
        let position = index as f64 / f64::from(probes);
        let reference = sample_ramp(&stops, position).unwrap();
        let cached = table.sample(position).unwrap();
        let error = reference
            .iter()
            .zip(cached.iter())
            .map(|(expected, actual)| expected.abs_diff(*actual))
            .max()
            .unwrap();
        if error > largest {
            largest = error;
            largest_position = position;
        }
    }

    // Measured fixture documentation: nearest-neighbor resolution 1024 has a
    // largest channel error of 5 over this 4097-point deterministic probe set.
    assert_eq!(largest, 5, "largest error at position {largest_position}");
}
