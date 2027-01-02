use flash_render::raster::render_frame;
use flash_render::scene::parse;

fn hash(bytes: &[u8]) -> u64 {
    let mut value = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        value ^= u64::from(*byte);
        value = value.wrapping_mul(0x0000_0100_0000_01b3);
    }
    value
}

fn fixture(name: &str) -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/raster/");
    std::fs::read_to_string(format!("{path}{name}")).unwrap()
}

fn pixel(frame: &flash_render::canvas::Frame, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * frame.width() + x) * 4) as usize;
    frame.bytes()[start..start + 4].try_into().unwrap()
}

fn assert_showcase(
    fixture_name: &str,
    expected_hashes: [u64; 3],
    probes: [[(u32, u32, [u8; 4]); 2]; 3],
) {
    let scene = parse(&fixture(fixture_name)).unwrap();
    let frames: Vec<_> = [0, 2, 4]
        .into_iter()
        .map(|frame_index| render_frame(&scene, frame_index).unwrap())
        .collect();
    for (step, (frame_index, frame)) in [0, 2, 4].into_iter().zip(frames.iter()).enumerate() {
        assert_eq!(
            hash(frame.bytes()),
            expected_hashes[step],
            "{fixture_name} frame {frame_index} golden hash"
        );
        for (x, y, expected) in probes[step] {
            assert_eq!(
                pixel(&frame, x, y),
                expected,
                "{fixture_name} frame {frame_index} pixel ({x},{y})"
            );
        }
    }
}

#[test]
fn wide_showcase_first_middle_last_match_golden_hashes_and_probes() {
    assert_showcase(
        "showcase-wide.json",
        [
            2355682751650238096,
            4585354813798451192,
            9951515341674103845,
        ],
        [
            [(31, 0, [16, 32, 48, 255]), (4, 5, [255, 168, 38, 255])],
            [(31, 0, [16, 32, 48, 255]), (15, 6, [255, 168, 38, 255])],
            [(31, 0, [16, 32, 48, 255]), (26, 7, [255, 168, 38, 255])],
        ],
    );
}

#[test]
fn tall_showcase_first_middle_last_match_golden_hashes_and_probes() {
    assert_showcase(
        "showcase-tall.json",
        [
            16363034945800106885,
            4319136413205021049,
            10641528066407935669,
        ],
        [
            [(17, 0, [16, 32, 48, 255]), (4, 6, [255, 168, 38, 255])],
            [(17, 0, [16, 32, 48, 255]), (8, 13, [255, 168, 38, 255])],
            [(17, 0, [16, 32, 48, 255]), (12, 20, [255, 168, 38, 255])],
        ],
    );
}
