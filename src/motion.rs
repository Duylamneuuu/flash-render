//! Frame clocks and linear keyframe sampling.
//!
//! Frame numbers are zero-based and valid frames end before `frames`. Keyframe
//! times are frame numbers, strictly increase, and linearly interpolate inside
//! their span. Samples outside the keyed span clamp to the nearest endpoint.

use crate::cache::{normalize_ranges, FrameRange};

/// Maximum frame rate shared with the v1 scene contract.
pub const MAX_FPS: u32 = 240;

/// A bounded zero-based frame clock.
///
/// The clock stores only the rate and exact frame count. Timestamp queries are
/// computed on demand in constant memory, so long movies can be streamed frame
/// by frame without storing their timestamps or frames.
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

/// Export sorted, deduplicated zero-based timeline cue points for preview selection.
///
/// `candidates` are frame numbers collected from keyframes, repeat boundaries or
/// caller-supplied markers. Frame `0` and the final frame `frames - 1` are always
/// included so a preview can represent both timeline ends. Coincident candidates
/// collapse to one cue. Every candidate must be inside the bounded timeline;
/// malformed input is an error naming the failing field rather than silently
/// dropping a cue.
pub fn timeline_cues(frames: u32, candidates: &[u32]) -> Result<Vec<u32>, String> {
    if frames == 0 {
        return Err("timeline frames must be greater than zero".to_string());
    }
    let last = frames - 1;
    let mut cues = std::collections::BTreeSet::from([0, last]);
    for (index, frame) in candidates.iter().enumerate() {
        if *frame >= frames {
            return Err(format!(
                "timeline cue candidate at index {index} is frame {frame}, outside 0..={last} for {frames} frames"
            ));
        }
        cues.insert(*frame);
    }
    Ok(cues.into_iter().collect())
}

/// Which side of a step interval carries the instantaneous jump.
///
/// Interior jump times are right-continuous: sampling exactly at a jump uses
/// the value after the jump. The final time `1.0` always uses output `1.0`.
/// This is the duplicate-time policy for stepped easing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepPosition {
    /// Jump at the start of each interval, including time zero.
    JumpStart,
    /// Jump at the end of each interval, with the final jump at time one.
    JumpEnd,
}

/// A bounded stepped timing curve over normalized time `0..=1`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SteppedEasing {
    steps: u32,
    position: StepPosition,
}

impl SteppedEasing {
    /// Create a stepped curve with at least one interval.
    pub fn new(steps: u32, position: StepPosition) -> Result<Self, String> {
        if steps == 0 {
            return Err("steps must be greater than zero".to_string());
        }
        Ok(SteppedEasing { steps, position })
    }

    /// Number of intervals in the curve.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// Jump position policy.
    pub fn position(&self) -> StepPosition {
        self.position
    }

    /// Evaluate at normalized time `time`. Inputs outside `0..=1` and
    /// non-finite inputs are errors rather than clamped silently.
    pub fn sample01(&self, time: f64) -> Result<f64, String> {
        validate_unit_time(time)?;
        if time == 1.0 {
            return Ok(1.0);
        }
        let position = scaled_interval(time, self.steps);
        let scale = f64::from(self.steps);
        let position = f64::from(position);
        let value = match self.position {
            StepPosition::JumpEnd => position / scale,
            StepPosition::JumpStart => (position + 1.0) / scale,
        };
        Ok(value.min(1.0))
    }
}

/// A cubic Bézier timing curve over normalized time.
///
/// The curve endpoints are `(0, 0)` and `(1, 1)`. Control-point time
/// coordinates `x1` and `x2` must be finite and inside `0..=1`; this makes the
/// curve's time coordinate monotonic and gives each input time one canonical
/// answer. Output controls `y1` and `y2` may be any finite values, permitting
/// deliberate overshoot. `y1 = 0.0` gives a flat start tangent and
/// `y2 = 1.0` gives a flat end tangent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezierEasing {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl CubicBezierEasing {
    /// Create a cubic Bézier timing curve, rejecting non-finite controls and
    /// time controls outside the monotonic unit interval.
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Result<Self, String> {
        for (name, value) in [("x1", x1), ("x2", x2)] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(format!(
                    "cubic control {name} must be finite and inside 0..=1"
                ));
            }
        }
        for (name, value) in [("y1", y1), ("y2", y2)] {
            if !value.is_finite() {
                return Err(format!("cubic control {name} must be finite"));
            }
        }
        Ok(CubicBezierEasing { x1, y1, x2, y2 })
    }

    /// Control points `(x1, y1, x2, y2)`.
    pub fn controls(&self) -> (f64, f64, f64, f64) {
        (self.x1, self.y1, self.x2, self.y2)
    }

    /// Evaluate at normalized input time `time`. The inversion bisects the
    /// monotonic time coordinate to the representable parameter precision,
    /// then samples the output curve at the solved curve parameter. This is
    /// deliberately stable near flat horizontal tangents.
    pub fn sample01(&self, time: f64) -> Result<f64, String> {
        validate_unit_time(time)?;
        if time == 0.0 {
            return Ok(0.0);
        }
        if time == 1.0 {
            return Ok(1.0);
        }
        let parameter = self.solve_parameter(time);
        let value = cubic_at(self.y1, self.y2, parameter);
        if value.is_finite() {
            Ok(value)
        } else {
            Err("cubic easing output is not finite".to_string())
        }
    }

    fn solve_parameter(&self, time: f64) -> f64 {
        if self.x1 == 1.0 && self.x2 == 0.0 {
            return 0.5 + ((time - 0.5) / 4.0).cbrt();
        }
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..64 {
            let parameter = (low + high) / 2.0;
            if cubic_at(self.x1, self.x2, parameter) < time {
                low = parameter;
            } else {
                high = parameter;
            }
        }
        (low + high) / 2.0
    }
}

/// A normalized timing curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    /// Linear timing; output equals input.
    Linear,
    /// Stepped timing with an explicit duplicate-time jump policy.
    Stepped(SteppedEasing),
    /// Cubic Bézier timing with monotonic input-time controls.
    CubicBezier(CubicBezierEasing),
}

impl Easing {
    /// Evaluate this timing curve at normalized time `time`.
    pub fn sample01(&self, time: f64) -> Result<f64, String> {
        match self {
            Easing::Linear => validate_unit_time(time).map(|()| time),
            Easing::Stepped(curve) => curve.sample01(time),
            Easing::CubicBezier(curve) => curve.sample01(time),
        }
    }
}

/// A non-empty half-open frame range repeated by a group-local timeline.
///
/// The first iteration is `[start, end)`. Once local time reaches `end`, the
/// range starts again at `start`; there is no separate terminal repeat count in
/// this primitive because the enclosing scene timeline determines where the
/// final, possibly partial, cycle stops.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RepeatRange {
    start: u32,
    end: u32,
}

impl RepeatRange {
    /// Create a half-open repeat range. A zero-duration or inverted range is
    /// rejected explicitly instead of causing a modulo-by-zero or ambiguous
    /// sample.
    pub fn new(start: u32, end: u32) -> Result<RepeatRange, String> {
        if end <= start {
            return Err(format!(
                "repeat range end {end} must be greater than start {start}; zero-duration repeats are not supported"
            ));
        }
        Ok(RepeatRange { start, end })
    }

    /// First frame in the repeated range.
    pub fn start(&self) -> u32 {
        self.start
    }

    /// First frame after the repeated range.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// Number of frames in one repeat cycle.
    pub fn frame_count(&self) -> u32 {
        self.end - self.start
    }
}

/// A group-local time transform with a signed frame offset and optional repeat.
///
/// Positive `offset` delays the group: parent frames before the offset are
/// inactive rather than clamped. Negative offsets shift the child forward in
/// its local timeline. After offsetting, a repeat range maps local time into
/// its half-open cycle using exact integer modulo arithmetic. The transform is
/// stateless and stores no sampled frames.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GroupTimeTransform {
    offset: i64,
    repeat: Option<RepeatRange>,
}

impl GroupTimeTransform {
    /// Create a transform. Every signed offset is accepted; only a resulting
    /// local frame outside the `u32` frame representation is an evaluation
    /// error.
    pub fn new(offset: i64, repeat: Option<RepeatRange>) -> GroupTimeTransform {
        GroupTimeTransform { offset, repeat }
    }

    /// Signed frame offset subtracted from parent time.
    pub fn offset(&self) -> i64 {
        self.offset
    }

    /// Optional repeated local frame range.
    pub fn repeat(&self) -> Option<RepeatRange> {
        self.repeat
    }

    /// Evaluate one parent frame as a group-local frame.
    ///
    /// Returns `None` while a positive delay keeps the group inactive. Returns
    /// an error when a negative offset would produce a frame outside the `u32`
    /// representation instead of wrapping silently.
    pub fn local_frame(&self, parent_frame: u32) -> Result<Option<u32>, String> {
        let shifted = i128::from(parent_frame) - i128::from(self.offset);
        if shifted < 0 {
            return Ok(None);
        }
        if shifted > i128::from(u32::MAX) {
            return Err(format!(
                "group local frame from parent frame {parent_frame} and offset {} outside u32",
                self.offset
            ));
        }
        let mut local = shifted as u32;
        if let Some(repeat) = self.repeat {
            if local >= repeat.start() {
                local = repeat.start() + (local - repeat.start()) % repeat.frame_count();
            }
        }
        Ok(Some(local))
    }
}

/// Evaluate nested group-local transforms from outermost to innermost.
///
/// If any positive delay is inactive, the whole nested branch is inactive and
/// later transforms are not evaluated. This composition is exact for nested
/// delays: their inactive periods combine in the order supplied, and without
/// repeats positive offsets sum. The input slice is borrowed only; no depth-sized
/// allocation is made here.
pub fn nested_group_local_frame(
    transforms: &[GroupTimeTransform],
    frame: u32,
) -> Result<Option<u32>, String> {
    let mut current = Some(frame);
    for transform in transforms {
        let Some(parent_frame) = current else {
            return Ok(None);
        };
        current = transform.local_frame(parent_frame)?;
    }
    Ok(current)
}

/// Maximum number of parent frame spans returned by repeat mapping.
///
/// The cap bounds memory for very long parent timelines with very short repeat
/// cycles. If exact output needs more spans, trailing output is merged into a
/// conservative continuous span; no changed frame is left outside the result.
pub const MAX_REPEAT_PARENT_SPANS: usize = 1024;

fn validate_keys_in_timeline(keys: &[(u32, f64)], timeline_frames: u32) -> Result<(), String> {
    if timeline_frames == 0 {
        return Err("timeline frames must be greater than zero".to_string());
    }
    validate_keys(keys)?;
    for (frame, _) in keys {
        if *frame >= timeline_frames {
            return Err(format!(
                "keyframe frame {frame} outside 0..{timeline_frames}"
            ));
        }
    }
    Ok(())
}

/// Return a sorted copy of `keys` with one key moved to `new_frame`.
///
/// The key keeps its value and identity even when the move crosses other
/// keyframes. `new_frame` must be inside the timeline and must not collide
/// with another keyframe. Moving to the existing frame is a valid no-op.
pub fn move_keyframe(
    keys: &[(u32, f64)],
    key_index: usize,
    new_frame: u32,
    timeline_frames: u32,
) -> Result<Vec<(u32, f64)>, String> {
    validate_keys_in_timeline(keys, timeline_frames)?;
    if key_index >= keys.len() {
        return Err(format!("key index {key_index} outside 0..{}", keys.len()));
    }
    if new_frame >= timeline_frames {
        return Err(format!(
            "new keyframe frame {new_frame} outside 0..{timeline_frames}"
        ));
    }
    if keys
        .iter()
        .enumerate()
        .any(|(index, (frame, _))| index != key_index && *frame == new_frame)
    {
        return Err(format!(
            "new keyframe frame {new_frame} collides with another key"
        ));
    }

    let mut moved = keys.to_vec();
    let (_, value) = moved.remove(key_index);
    let insert_at = moved
        .iter()
        .position(|(frame, _)| new_frame < *frame)
        .unwrap_or(moved.len());
    moved.insert(insert_at, (new_frame, value));
    Ok(moved)
}

/// Compute conservative local-time spans affected by moving one keyframe.
///
/// The result is a superset of every frame whose linear sample can change.
/// Frames at or before the nearest unchanged key to the left, and at or after
/// the nearest unchanged key to the right, are excluded. If the move crosses
/// other keys, those keys cannot act as stable boundaries, so the span widens
/// to the surrounding unchanged keys. A single-key track is constant under
/// clamping and therefore produces no dirty span.
pub fn moved_keyframe_spans(
    keys: &[(u32, f64)],
    key_index: usize,
    new_frame: u32,
    timeline_frames: u32,
) -> Result<Vec<FrameRange>, String> {
    validate_keys_in_timeline(keys, timeline_frames)?;
    move_keyframe(keys, key_index, new_frame, timeline_frames)?;

    let old_frame = keys[key_index].0;
    if old_frame == new_frame || keys.len() == 1 {
        return Ok(Vec::new());
    }

    let first_position = old_frame.min(new_frame);
    let last_position = old_frame.max(new_frame);
    let crosses_fixed_key = keys.iter().enumerate().any(|(index, (frame, _))| {
        index != key_index && first_position < *frame && *frame < last_position
    });
    let left_boundary = keys
        .iter()
        .enumerate()
        .filter(|(index, (frame, _))| *index != key_index && *frame < first_position)
        .map(|(_, (frame, _))| *frame)
        .max();
    let right_boundary = keys
        .iter()
        .enumerate()
        .filter(|(index, (frame, _))| *index != key_index && *frame > last_position)
        .map(|(_, (frame, _))| *frame)
        .min();

    let mut start = left_boundary.map_or(0, |frame| frame + 1);
    let mut end = right_boundary.unwrap_or(timeline_frames);
    if !crosses_fixed_key && left_boundary.is_none() {
        // While both versions are before their first key, both clamp to the
        // moved key's unchanged value. The first position itself is equal too.
        start = first_position + 1;
    }
    if !crosses_fixed_key && right_boundary.is_none() {
        // At and after the later position both versions clamp to, or sample,
        // the moved key's unchanged value.
        end = last_position;
    }
    if end <= start {
        return Ok(Vec::new());
    }
    Ok(vec![FrameRange::new(start, end)?])
}

fn clipped_parent_span(start: i128, end: i128, parent_frames: u32) -> Option<FrameRange> {
    let start = start.max(0);
    let end = end.min(i128::from(parent_frames));
    if end <= start {
        return None;
    }
    FrameRange::new(start as u32, end as u32).ok()
}

fn shifted_span_once(span: FrameRange, offset: i64, parent_frames: u32) -> Option<FrameRange> {
    clipped_parent_span(
        i128::from(span.start()) + i128::from(offset),
        i128::from(span.end()) + i128::from(offset),
        parent_frames,
    )
}

fn intersect_bounds(span: FrameRange, start: u32, end: u32) -> Option<FrameRange> {
    let start = span.start().max(start);
    let end = span.end().min(end);
    if end <= start {
        return None;
    }
    FrameRange::new(start, end).ok()
}

fn append_ordered_span(spans: &mut Vec<FrameRange>, span: FrameRange) {
    if let Some(last) = spans.last_mut() {
        if span.start() <= last.end() {
            if span.end() > last.end() {
                *last =
                    FrameRange::new(last.start(), span.end()).expect("merged span is non-empty");
            }
            return;
        }
    }
    spans.push(span);
}

fn append_bounded_span(spans: &mut Vec<FrameRange>, span: FrameRange) {
    if spans.len() < MAX_REPEAT_PARENT_SPANS {
        append_ordered_span(spans, span);
        return;
    }
    if let Some(last) = spans.last_mut() {
        if span.end() > last.end() {
            *last = FrameRange::new(last.start(), span.end()).expect("merged span is non-empty");
        }
    }
}

fn floor_div_positive(value: i128, divisor: i128) -> i128 {
    debug_assert!(divisor > 0);
    value.div_euclid(divisor)
}

fn repeat_cycle_bounds(
    dirty: FrameRange,
    repeat: RepeatRange,
    offset: i64,
    parent_frames: u32,
) -> Option<(i128, i128)> {
    let cycle_len = i128::from(repeat.frame_count());
    let dirty_start = i128::from(dirty.start());
    let dirty_end = i128::from(dirty.end());
    let shifted_start = -i128::from(offset);
    let shifted_end = i128::from(parent_frames) - i128::from(offset);

    let first_cycle = (floor_div_positive(shifted_start - dirty_end, cycle_len) + 1).max(0);
    let last_cycle = floor_div_positive(shifted_end - dirty_start - 1, cycle_len);
    (first_cycle <= last_cycle).then_some((first_cycle, last_cycle))
}

fn append_repeated_residues(
    spans: &mut Vec<FrameRange>,
    residues: &[FrameRange],
    repeat: RepeatRange,
    offset: i64,
    parent_frames: u32,
) {
    let cycle_len = i128::from(repeat.frame_count());
    let offset_i128 = i128::from(offset);
    let mut entries = Vec::new();
    for dirty in residues {
        if let Some(bounds) = repeat_cycle_bounds(*dirty, repeat, offset, parent_frames) {
            entries.push((*dirty, bounds));
        }
    }
    if entries.is_empty() {
        return;
    }

    let first_cycle = entries
        .iter()
        .map(|(_, (first, _))| *first)
        .min()
        .expect("non-empty entries");
    let last_cycle = entries
        .iter()
        .map(|(_, (_, last))| *last)
        .max()
        .expect("non-empty entries");
    let first_start = entries
        .iter()
        .map(|(dirty, (first, _))| i128::from(dirty.start()) + *first * cycle_len + offset_i128)
        .min()
        .expect("non-empty entries");
    let final_end = entries
        .iter()
        .map(|(dirty, (_, last))| i128::from(dirty.end()) + *last * cycle_len + offset_i128)
        .max()
        .expect("non-empty entries");

    // A residue covering the whole repeat emits adjacent intervals in every
    // cycle. Collapse them arithmetically rather than iterating once per cycle.
    if entries.len() == 1 {
        let (dirty, (first, last)) = entries[0];
        if dirty.start() == repeat.start() && dirty.end() == repeat.end() {
            let start = i128::from(dirty.start()) + first * cycle_len + offset_i128;
            let end = i128::from(dirty.end()) + last * cycle_len + offset_i128;
            if let Some(span) = clipped_parent_span(start, end, parent_frames) {
                append_bounded_span(spans, span);
            }
            return;
        }
    }

    // With any clean gap inside a cycle, each cycle contributes at least one
    // separate exact span. If there are more cycles than the output cap, the
    // exact result cannot fit and the convex hull is the bounded conservative
    // representation. Otherwise cycle iteration is bounded by the cap.
    if last_cycle - first_cycle + 1 > MAX_REPEAT_PARENT_SPANS as i128 {
        if let Some(span) = clipped_parent_span(first_start, final_end, parent_frames) {
            append_bounded_span(spans, span);
        }
        return;
    }

    'cycles: for cycle in first_cycle..=last_cycle {
        for (dirty, (first, last)) in &entries {
            if cycle < *first || cycle > *last {
                continue;
            }
            let start = i128::from(dirty.start()) + cycle * cycle_len + offset_i128;
            let end = i128::from(dirty.end()) + cycle * cycle_len + offset_i128;
            let Some(span) = clipped_parent_span(start, end, parent_frames) else {
                continue;
            };
            if spans.len() >= MAX_REPEAT_PARENT_SPANS {
                if let Some(conservative) = clipped_parent_span(start, final_end, parent_frames) {
                    append_bounded_span(spans, conservative);
                }
                break 'cycles;
            }
            append_bounded_span(spans, span);
        }
    }
}

/// Map dirty child-local frame spans through a group time transform.
///
/// Without a repeat this is the inverse of the signed offset. With a repeat,
/// dirty time inside the repeated range is emitted once per intersecting
/// cycle, including a final partial parent cycle. Dirty local time after the
/// repeat end is unreachable because modulo wrapping never produces it. The
/// result is ordered, merged where adjacent, bounded by
/// `MAX_REPEAT_PARENT_SPANS`, and conservative when the cap requires merging.
pub fn local_spans_to_parent(
    local_spans: &[FrameRange],
    transform: GroupTimeTransform,
    parent_frames: u32,
) -> Result<Vec<FrameRange>, String> {
    if parent_frames == 0 {
        return Err("parent frames must be greater than zero".to_string());
    }
    let normalized = normalize_ranges(local_spans.to_vec());
    let mut parent_spans = Vec::new();
    let Some(repeat) = transform.repeat() else {
        for span in normalized {
            if let Some(mapped) = shifted_span_once(span, transform.offset(), parent_frames) {
                append_bounded_span(&mut parent_spans, mapped);
            }
        }
        return Ok(normalize_ranges(parent_spans));
    };

    let mut repeated_residues = Vec::new();
    for span in normalized {
        if let Some(before_repeat) = intersect_bounds(span, 0, repeat.start()) {
            if let Some(mapped) =
                shifted_span_once(before_repeat, transform.offset(), parent_frames)
            {
                append_bounded_span(&mut parent_spans, mapped);
            }
        }
        if let Some(repeated) = intersect_bounds(span, repeat.start(), repeat.end()) {
            repeated_residues.push(repeated);
        }
    }
    let repeated_residues = normalize_ranges(repeated_residues);
    append_repeated_residues(
        &mut parent_spans,
        &repeated_residues,
        repeat,
        transform.offset(),
        parent_frames,
    );
    Ok(normalize_ranges(parent_spans))
}

/// Compute parent-time dirty spans for a moved keyframe in a repeated or
/// offset group-local timeline. `local_timeline_frames` bounds the keyframe
/// track itself, while `parent_frames` bounds emitted parent-time spans.
pub fn moved_keyframe_parent_spans(
    keys: &[(u32, f64)],
    key_index: usize,
    new_frame: u32,
    local_timeline_frames: u32,
    transform: GroupTimeTransform,
    parent_frames: u32,
) -> Result<Vec<FrameRange>, String> {
    let local = moved_keyframe_spans(keys, key_index, new_frame, local_timeline_frames)?;
    local_spans_to_parent(&local, transform, parent_frames)
}

fn scaled_interval(time: f64, steps: u32) -> u32 {
    let scale = f64::from(steps);
    let mut index = (time * scale).floor() as i64;
    for _ in 0..4 {
        if index > 0 && time < index as f64 / scale {
            index -= 1;
            continue;
        }
        if index < i64::from(steps) && time >= (index + 1) as f64 / scale {
            index += 1;
            continue;
        }
        break;
    }
    index.clamp(0, i64::from(steps) - 1) as u32
}

fn validate_unit_time(time: f64) -> Result<(), String> {
    if !time.is_finite() || !(0.0..=1.0).contains(&time) {
        return Err("normalized easing time must be finite and inside 0..=1".to_string());
    }
    Ok(())
}

fn cubic_at(a1: f64, a2: f64, t: f64) -> f64 {
    let inverse = 1.0 - t;
    3.0 * inverse * inverse * t * a1 + 3.0 * inverse * t * t * a2 + t * t * t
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
