use flash_render::blend::{
    blend, composite_row_mode_clipped, composite_tile, composite_tile_row, BlendMode,
};

// The fixed corpus uses exact rational arithmetic, so there is no acceptable
// code-value drift: even one rounding difference is a production/reference bug.
const ROUNDING_TOLERANCE: u8 = 0;
const MODES: [BlendMode; 2] = [BlendMode::SourceOver, BlendMode::Multiply];
const CORPUS_COLORS: [[u8; 3]; 8] = [
    [0, 0, 0],
    [255, 255, 255],
    [1, 2, 3],
    [254, 253, 252],
    [200, 100, 50],
    [20, 40, 60],
    [255, 0, 0],
    [0, 255, 128],
];
const CORPUS_ALPHAS: [u8; 7] = [0, 1, 2, 127, 128, 254, 255];

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a
}

/// Small exact rational implementation used only by this slow reference. It
/// deliberately follows the normalized compositing equations instead of the
/// production lane's specialized integer denominators and fast paths.
#[derive(Clone, Copy, Debug)]
struct Rational {
    numerator: u128,
    denominator: u128,
}

impl Rational {
    fn new(numerator: u128, denominator: u128) -> Rational {
        assert!(denominator != 0);
        let divisor = gcd(numerator, denominator);
        Rational {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        }
    }

    fn one() -> Rational {
        Rational::new(1, 1)
    }

    fn byte(value: u8) -> Rational {
        Rational::new(u128::from(value), 255)
    }

    fn is_zero(self) -> bool {
        self.numerator == 0
    }

    fn add(self, other: Rational) -> Rational {
        Rational::new(
            self.numerator * other.denominator + other.numerator * self.denominator,
            self.denominator * other.denominator,
        )
    }

    fn sub(self, other: Rational) -> Rational {
        let left = self.numerator * other.denominator;
        let right = other.numerator * self.denominator;
        assert!(
            left >= right,
            "negative rational in reference implementation"
        );
        Rational::new(left - right, self.denominator * other.denominator)
    }

    fn mul(self, other: Rational) -> Rational {
        Rational::new(
            self.numerator * other.numerator,
            self.denominator * other.denominator,
        )
    }

    fn div(self, other: Rational) -> Rational {
        assert!(other.numerator != 0, "division by zero rational");
        Rational::new(
            self.numerator * other.denominator,
            self.denominator * other.numerator,
        )
    }

    /// Round a normalized exact rational to the nearest byte, half up.
    fn round_byte(self) -> u8 {
        let scaled = self.numerator * 255;
        u8::try_from((scaled * 2 + self.denominator) / (self.denominator * 2))
            .expect("normalized reference channel must fit a byte")
    }
}

fn reference_scale_opacity(alpha: u8, opacity: u8) -> u8 {
    Rational::new(u128::from(alpha) * u128::from(opacity), 255 * 255).round_byte()
}

fn reference_blend(mode: BlendMode, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_alpha = Rational::byte(src[3]);
    let dst_alpha = Rational::byte(dst[3]);
    let one = Rational::one();
    let out_alpha = src_alpha.add(dst_alpha.mul(one.sub(src_alpha)));
    if out_alpha.is_zero() {
        return [0, 0, 0, 0];
    }

    let mut out = [0, 0, 0, out_alpha.round_byte()];
    for channel in 0..3 {
        let src_color = Rational::byte(src[channel]);
        let dst_color = Rational::byte(dst[channel]);
        let premultiplied_color = match mode {
            BlendMode::SourceOver => src_color
                .mul(src_alpha)
                .add(dst_color.mul(dst_alpha).mul(one.sub(src_alpha))),
            BlendMode::Multiply => src_alpha
                .mul(dst_alpha)
                .mul(src_color)
                .mul(dst_color)
                .add(src_alpha.mul(one.sub(dst_alpha)).mul(src_color))
                .add(dst_alpha.mul(one.sub(src_alpha)).mul(dst_color)),
        };
        out[channel] = premultiplied_color.div(out_alpha).round_byte();
    }
    out
}

fn corpus_pixels() -> Vec<[u8; 4]> {
    let mut pixels = Vec::new();
    for color in CORPUS_COLORS {
        for alpha in CORPUS_ALPHAS {
            pixels.push([color[0], color[1], color[2], alpha]);
        }
    }
    pixels
}

fn corpus_pixel(index: usize) -> [u8; 4] {
    let color = CORPUS_COLORS[index % CORPUS_COLORS.len()];
    let alpha = CORPUS_ALPHAS[(index * 3 + 1) % CORPUS_ALPHAS.len()];
    [color[0], color[1], color[2], alpha]
}

fn patterned_pixels(count: usize, salt: usize) -> Vec<[u8; 4]> {
    (0..count)
        .map(|index| corpus_pixel(index * 5 + salt))
        .collect()
}

fn bytes(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels.iter().flatten().copied().collect()
}

fn pixel_at(row: &[u8], index: usize) -> [u8; 4] {
    let start = index * 4;
    let mut pixel = [0; 4];
    pixel.copy_from_slice(&row[start..start + 4]);
    pixel
}

fn assert_within_rounding_tolerance(actual: [u8; 4], expected: [u8; 4], label: String) {
    for channel in 0..4 {
        let difference = actual[channel].abs_diff(expected[channel]);
        assert!(
            difference == ROUNDING_TOLERANCE,
            "{label}: channel {channel} actual {actual:?} expected {expected:?} difference {difference} exceeds tolerance {ROUNDING_TOLERANCE}"
        );
    }
}

fn reference_row_clipped(
    destination: &[u8],
    destination_x: i32,
    source: &[u8],
    opacity: u8,
    mode: BlendMode,
) -> (Vec<u8>, usize) {
    let mut out = destination.to_vec();
    let destination_pixels = destination.len() / 4;
    let source_pixels = source.len() / 4;
    let mut composited = 0;
    for source_index in 0..source_pixels {
        let out_x = i64::from(destination_x) + source_index as i64;
        if out_x < 0 || out_x >= destination_pixels as i64 {
            continue;
        }
        let mut src = pixel_at(source, source_index);
        src[3] = reference_scale_opacity(src[3], opacity);
        let dst = pixel_at(destination, out_x as usize);
        let blended = reference_blend(mode, src, dst);
        let start = out_x as usize * 4;
        out[start..start + 4].copy_from_slice(&blended);
        composited += 1;
    }
    (out, composited)
}

fn reference_tile(destination: &[u8], source: &[u8], opacity: u8, mode: BlendMode) -> Vec<u8> {
    assert_eq!(destination.len(), source.len());
    let mut out = destination.to_vec();
    for index in (0..source.len()).step_by(4) {
        let mut src = [0; 4];
        src.copy_from_slice(&source[index..index + 4]);
        src[3] = reference_scale_opacity(src[3], opacity);
        let mut dst = [0; 4];
        dst.copy_from_slice(&destination[index..index + 4]);
        out[index..index + 4].copy_from_slice(&reference_blend(mode, src, dst));
    }
    out
}

#[test]
fn fixed_corpus_matches_independent_exact_rational_scalar_for_every_mode() {
    let corpus = corpus_pixels();
    assert_eq!(corpus.len(), 56);
    let mut cases = 0;
    for mode in MODES {
        for src in &corpus {
            for dst in &corpus {
                let label = format!("mode {mode:?} src {src:?} dst {dst:?}");
                assert_within_rounding_tolerance(
                    blend(mode, *src, *dst),
                    reference_blend(mode, *src, *dst),
                    label,
                );
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 56 * 56 * MODES.len());
}

#[test]
fn fixed_row_replay_matches_reference_across_clipping_opacity_and_modes() {
    let destination_pixels = patterned_pixels(8, 2);
    let source_pixels = patterned_pixels(6, 9);
    let destination = bytes(&destination_pixels);
    let source = bytes(&source_pixels);

    for mode in MODES {
        for offset in [-3, 0, 6] {
            for opacity in [0, 1, 127, 255] {
                let (expected, expected_count) =
                    reference_row_clipped(&destination, offset, &source, opacity, mode);
                let mut actual = destination.clone();
                let count = composite_row_mode_clipped(&mut actual, offset, &source, opacity, mode)
                    .unwrap();
                assert_eq!(
                    count, expected_count,
                    "mode {mode:?} offset {offset} opacity {opacity}"
                );
                assert_eq!(
                    actual, expected,
                    "mode {mode:?} offset {offset} opacity {opacity}"
                );
            }
        }
    }
}

#[test]
fn fixed_tile_replay_matches_reference_across_fast_paths_and_odd_dimensions() {
    let width = 5;
    let height = 3;
    let source = bytes(&patterned_pixels(width * height, 4));
    let destination = bytes(&patterned_pixels(width * height, 17));

    for mode in MODES {
        for opacity in [0, 1, 128, 255] {
            let expected = reference_tile(&destination, &source, opacity, mode);
            let mut actual = destination.clone();
            let pixels = composite_tile(
                &mut actual,
                &source,
                width as u32,
                height as u32,
                opacity,
                mode,
            )
            .unwrap();
            assert_eq!(pixels, width * height);
            assert_eq!(actual, expected, "mode {mode:?} opacity {opacity}");

            let row_len = width * 4;
            let mut actual_row = destination[..row_len].to_vec();
            composite_tile_row(&mut actual_row, &source[..row_len], opacity, mode).unwrap();
            assert_eq!(
                actual_row,
                expected[..row_len],
                "first row mode {mode:?} opacity {opacity}"
            );
        }
    }
}

#[test]
fn uniform_opaque_and_transparent_boundary_rows_match_reference_exactly() {
    let destination_pixels = patterned_pixels(7, 3);
    let destination = bytes(&destination_pixels);
    for mode in MODES {
        for source_pixels in [vec![[200, 100, 50, 255]; 7], vec![[77, 88, 99, 0]; 7]] {
            for opacity in [0, 255] {
                let source = bytes(&source_pixels);
                let expected = reference_tile(&destination, &source, opacity, mode);
                let mut actual = destination.clone();
                composite_tile_row(&mut actual, &source, opacity, mode).unwrap();
                assert_eq!(
                    actual, expected,
                    "mode {mode:?} source {source_pixels:?} opacity {opacity}"
                );
            }
        }
    }

    for mode in MODES {
        assert_eq!(
            blend(mode, [9, 8, 7, 0], [6, 5, 4, 0]),
            [0, 0, 0, 0],
            "mode {mode:?} must canonicalize transparent black"
        );
    }
}
