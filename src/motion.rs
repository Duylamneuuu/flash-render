//! Frame clocks and linear keyframe sampling.
//!
//! Frame numbers are zero-based and valid frames end before `frames`. Keyframe
//! times are frame numbers, strictly increase, and linearly interpolate inside
//! their span. Samples outside the keyed span clamp to the nearest endpoint.

/// Maximum frame rate shared with the v1 scene contract.
pub const MAX_FPS: u32 = 240;

/// A bounded zero-based frame clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameClock {
    fps: u32,
    frames: u32,
}

impl FrameClock {
    /// Create a clock with `fps` in `1..=240` and a non-zero exact frame count.
    pub fn new(fps: u32, frames: u32) -> Result<FrameClock, String> {
        if fps == 0 || fps > MAX_FPS {
            return Err(format!("fps {fps} outside 1..={MAX_FPS}"));
        }
        if frames == 0 {
            return Err("frames must be greater than zero".to_string());
        }
        Ok(FrameClock { fps, frames })
    }

    /// Frames per second.
    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Exact number of frames in the timeline.
    pub fn frame_count(&self) -> u32 {
        self.frames
    }

    /// Full timeline duration in seconds. The last frame starts at
    /// `(frames - 1) / fps`, before this endpoint.
    pub fn duration_seconds(&self) -> f64 {
        f64::from(self.frames) / f64::from(self.fps)
    }

    /// Validate that a zero-based frame number is inside this timeline.
    pub fn validate_frame(&self, frame: u32) -> Result<(), String> {
        if frame >= self.frames {
            return Err(format!(
                "frame {frame} outside 0..{} for {frames} frames",
                self.frames,
                frames = self.frames
            ));
        }
        Ok(())
    }

    /// Start time of one valid frame in seconds.
    pub fn time_seconds(&self, frame: u32) -> Result<f64, String> {
        self.validate_frame(frame)?;
        Ok(f64::from(frame) / f64::from(self.fps))
    }

    /// Sample keys after validating the frame against this clock.
    pub fn sample(&self, keys: &[(u32, f64)], frame: u32) -> Result<f64, String> {
        self.validate_frame(frame)?;
        sample(keys, frame)
    }
}

fn validate_keys(keys: &[(u32, f64)]) -> Result<(), String> {
    if keys.is_empty() {
        return Err("keys must be non-empty".to_string());
    }
    let mut previous_frame = None;
    for (key_frame, value) in keys {
        if !value.is_finite() {
            return Err(format!(
                "keyframe value at frame {key_frame} must be finite"
            ));
        }
        if let Some(previous) = previous_frame {
            if *key_frame <= previous {
                return Err(format!(
                    "keyframe frame {key_frame} must be greater than {previous}"
                ));
            }
        }
        previous_frame = Some(*key_frame);
    }
    Ok(())
}

fn segment_index(keys: &[(u32, f64)], frame: u32) -> Option<usize> {
    if frame <= keys[0].0 || frame >= keys[keys.len() - 1].0 {
        return None;
    }
    keys.iter().position(|(key_frame, _)| frame < *key_frame)
}

fn integer_coordinate(value: f64) -> Option<i32> {
    if value.fract() == 0.0 && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        Some(value as i32)
    } else {
        None
    }
}

fn integer_numerator(start: i32, end: i32, span: u32, elapsed: u32) -> (i128, i128) {
    let span = i128::from(span);
    let start = i128::from(start);
    let delta = i128::from(end) - start;
    (start * span + delta * i128::from(elapsed), span)
}

fn interpolate_integer(start: i32, end: i32, span: u32, elapsed: u32) -> f64 {
    let (numerator, denominator) = integer_numerator(start, end, span, elapsed);
    if numerator % denominator == 0 {
        return (numerator / denominator) as f64;
    }
    numerator as f64 / denominator as f64
}

fn interpolate_f64(start_value: f64, end_value: f64, span: u32, elapsed: u32) -> f64 {
    let weighted = start_value * f64::from(span - elapsed) + end_value * f64::from(elapsed);
    if weighted.is_finite() {
        let result = weighted / f64::from(span);
        if result.is_finite() {
            return result;
        }
    }

    // Very large finite endpoints can overflow the integer-distance weighted
    // sum even though their interpolated result is representable. Fall back to
    // normalized weights in that case.
    let t = f64::from(elapsed) / f64::from(span);
    start_value * (1.0 - t) + end_value * t
}

/// Sample a strictly increasing linear keyframe track.
///
/// `keys` are `(frame, value)` pairs. Frames must strictly increase and values
/// must be finite. Frames before the first key clamp to the first value and
/// frames after the last key clamp to the last value; between keys the result
/// is linearly interpolated. Integer-valued endpoints inside the rectangle
/// coordinate range use widened integer arithmetic before conversion to `f64`,
/// so mathematically integral samples remain exact. This function intentionally
/// does not know the scene frame count; use [`FrameClock::sample`] when a clock
/// is available.
pub fn sample(keys: &[(u32, f64)], frame: u32) -> Result<f64, String> {
    validate_keys(keys)?;

    if frame <= keys[0].0 {
        return Ok(keys[0].1);
    }
    if frame >= keys[keys.len() - 1].0 {
        return Ok(keys[keys.len() - 1].1);
    }
    if let Some((_, value)) = keys.iter().find(|(key_frame, _)| *key_frame == frame) {
        return Ok(*value);
    }

    let next = segment_index(keys, frame).expect("frame is inside the key span");
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    let span = end_frame - start_frame;
    let elapsed = frame - start_frame;
    if let (Some(start), Some(end)) = (
        integer_coordinate(start_value),
        integer_coordinate(end_value),
    ) {
        return Ok(interpolate_integer(start, end, span, elapsed));
    }
    Ok(interpolate_f64(start_value, end_value, span, elapsed))
}

/// Sample an animated rectangle origin track and snap it by rounding down.
///
/// Integer-valued endpoints inside the `i32` rectangle coordinate range are
/// interpolated as an exact widened rational and use floor division. This avoids
/// losing a pixel when the exact rational is integral or just below an integer
/// but too close for `f64` to represent distinctly. Non-integer endpoints fall
/// back to [`sample`] followed by [`snap_rect_origin`].
pub fn snap_rect_origin_track(keys: &[(u32, f64)], frame: u32) -> Result<i32, String> {
    validate_keys(keys)?;
    if frame <= keys[0].0 {
        return snap_rect_origin(keys[0].1);
    }
    if frame >= keys[keys.len() - 1].0 {
        return snap_rect_origin(keys[keys.len() - 1].1);
    }
    if let Some((_, value)) = keys.iter().find(|(key_frame, _)| *key_frame == frame) {
        return snap_rect_origin(*value);
    }

    let next = segment_index(keys, frame).expect("frame is inside the key span");
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    if let (Some(start), Some(end)) = (
        integer_coordinate(start_value),
        integer_coordinate(end_value),
    ) {
        let span = end_frame - start_frame;
        let elapsed = frame - start_frame;
        let (numerator, denominator) = integer_numerator(start, end, span, elapsed);
        let floored = numerator.div_euclid(denominator);
        if floored < i128::from(i32::MIN) || floored > i128::from(i32::MAX) {
            return Err(format!(
                "rect origin track at frame {frame} outside i32 after rounding down"
            ));
        }
        return Ok(floored as i32);
    }

    snap_rect_origin(sample(keys, frame)?)
}

/// Snap an animated rectangle origin coordinate by rounding down.
///
/// Inputs must be finite and their floored value must fit in the `i32` origin
/// representation used by the geometry contract.
pub fn snap_rect_origin(value: f64) -> Result<i32, String> {
    if !value.is_finite() {
        return Err("rect origin value must be finite".to_string());
    }
    let floored = value.floor();
    if floored < f64::from(i32::MIN) || floored > f64::from(i32::MAX) {
        return Err(format!(
            "rect origin {value} outside i32 after rounding down"
        ));
    }
    Ok(floored as i32)
}
