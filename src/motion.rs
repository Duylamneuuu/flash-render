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

/// Sample a strictly increasing linear keyframe track.
///
/// `keys` are `(frame, value)` pairs. Frames must strictly increase and values
/// must be finite. Frames before the first key clamp to the first value and
/// frames after the last key clamp to the last value; between keys the result
/// is linearly interpolated. This function intentionally does not know the
/// scene frame count; use [`FrameClock::sample`] when a clock is available.
pub fn sample(keys: &[(u32, f64)], frame: u32) -> Result<f64, String> {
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

    if frame <= keys[0].0 {
        return Ok(keys[0].1);
    }
    if frame >= keys[keys.len() - 1].0 {
        return Ok(keys[keys.len() - 1].1);
    }

    let next = keys
        .iter()
        .position(|(key_frame, _)| frame < *key_frame)
        .expect("frame was clamped before the final key");
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    let t = f64::from(frame - start_frame) / f64::from(end_frame - start_frame);
    Ok(start_value * (1.0 - t) + end_value * t)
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
