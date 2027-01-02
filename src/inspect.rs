//! Versioned machine-readable diagnostics.
//!
//! The inspect lane owns the stable JSON representation used by lint and CLI
//! output. Schema v1 is a compact JSON object with a top-level `version` and a
//! `diagnostics` array. Diagnostic object field order is part of the snapshot:
//! `code`, `severity`, `node`, `path`, `frame`, then `hint`. Unknown or absent
//! optional values are explicit JSON nulls rather than omitted fields.

use crate::geometry::{FloatRect, GroupTransformContext};
use crate::image::ImageAssetCache;
use crate::motion::{GroupTimeTransform, RepeatRange};
use crate::scene::{Node, Scene, TextAlign};
use crate::text::{layout_text, TextAlignment};
use std::collections::HashSet;
use std::path::Path;

/// Current diagnostic JSON schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Initial stable diagnostic codes. Codes are lowercase ASCII kebab-case and
/// additions must remain append-only for compatibility.
pub mod codes {
    /// The document cannot be interpreted as a supported scene.
    pub const INVALID_SCENE: &str = "invalid-scene";
    /// One named field is malformed or outside its supported range.
    pub const INVALID_FIELD: &str = "invalid-field";
    /// An asset referenced by the scene cannot be found or decoded.
    pub const MISSING_ASSET: &str = "missing-asset";
    /// Text uses a glyph outside the documented deterministic font coverage.
    pub const UNSUPPORTED_GLYPH: &str = "unsupported-glyph";
    /// Visible content is clipped by the canvas or a group clip.
    pub const CLIPPED_CONTENT: &str = "clipped-content";
    /// A bounded memory, dimension, cache or worker limit was exceeded.
    pub const RESOURCE_LIMIT: &str = "resource-limit";
}

/// Diagnostic severity.
///
/// `Error` means the input cannot produce the requested render or export and
/// must make a CLI inspection fail. `Warning` means output can be produced but
/// is likely degraded or unintended. `Info` is a non-blocking observation that
/// may help an agent choose a fix or preview.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Severity {
    /// Non-blocking observation.
    Info,
    /// Valid output with likely degraded or unintended content.
    Warning,
    /// Invalid input that blocks the requested output.
    Error,
}

impl Severity {
    /// Stable lowercase JSON spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }

    /// Whether this severity blocks the requested render or export.
    pub fn blocks_output(self) -> bool {
        self == Severity::Error
    }
}

/// One stable v1 diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    code: String,
    severity: Severity,
    node: Option<String>,
    path: String,
    frame: Option<u32>,
    hint: String,
}

impl Diagnostic {
    /// Create a diagnostic after validating stable-code, path and text fields.
    ///
    /// `path` uses a small JSONPath-like convention: `$` is the document root
    /// and object/array fields are appended as in `$.nodes[0].width`. `node`
    /// and `frame` are optional contextual locators; use `None` when unknown.
    pub fn new(
        code: &str,
        severity: Severity,
        node: Option<&str>,
        path: &str,
        frame: Option<u32>,
        hint: &str,
    ) -> Result<Diagnostic, String> {
        validate_code(code)?;
        if path.is_empty() || !path.starts_with('$') {
            return Err("path must start at JSON document root $".to_string());
        }
        if hint.is_empty() {
            return Err("hint must be non-empty".to_string());
        }
        if let Some(node) = node {
            if node.is_empty() {
                return Err("node must be non-empty when present".to_string());
            }
        }
        Ok(Diagnostic {
            code: code.to_string(),
            severity,
            node: node.map(str::to_string),
            path: path.to_string(),
            frame,
            hint: hint.to_string(),
        })
    }

    /// Create an error diagnostic for input that blocks output.
    pub fn error(
        code: &str,
        node: Option<&str>,
        path: &str,
        frame: Option<u32>,
        hint: &str,
    ) -> Result<Diagnostic, String> {
        Self::new(code, Severity::Error, node, path, frame, hint)
    }

    /// Create a warning diagnostic for output that can be produced but is
    /// likely degraded or unintended.
    pub fn warning(
        code: &str,
        node: Option<&str>,
        path: &str,
        frame: Option<u32>,
        hint: &str,
    ) -> Result<Diagnostic, String> {
        Self::new(code, Severity::Warning, node, path, frame, hint)
    }

    /// Create an informational diagnostic.
    pub fn info(
        code: &str,
        node: Option<&str>,
        path: &str,
        frame: Option<u32>,
        hint: &str,
    ) -> Result<Diagnostic, String> {
        Self::new(code, Severity::Info, node, path, frame, hint)
    }

    /// Stable machine-readable code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Severity under the rules documented on [`Severity`].
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Optional stable node identifier.
    pub fn node(&self) -> Option<&str> {
        self.node.as_deref()
    }

    /// JSONPath-like field path rooted at `$`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Optional zero-based frame index.
    pub fn frame(&self) -> Option<u32> {
        self.frame
    }

    /// Actionable human-readable fix or interpretation hint.
    pub fn hint(&self) -> &str {
        &self.hint
    }

    /// Serialize this diagnostic object using the stable v1 field order.
    pub fn to_json(&self) -> String {
        let node = self
            .node
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        let frame = self
            .frame
            .map(|frame| frame.to_string())
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"code\":{},\"severity\":{},\"node\":{},\"path\":{},\"frame\":{},\"hint\":{}}}",
            json_string(&self.code),
            json_string(self.severity.as_str()),
            node,
            json_string(&self.path),
            frame,
            json_string(&self.hint)
        )
    }
}

/// Serialize diagnostics as a stable versioned JSON report.
///
/// Input diagnostic order is preserved. The output is compact, deterministic
/// and safe to snapshot exactly.
pub fn diagnostics_to_json(diagnostics: &[Diagnostic]) -> String {
    let diagnostics = diagnostics
        .iter()
        .map(Diagnostic::to_json)
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"version\":{SCHEMA_VERSION},\"diagnostics\":[{diagnostics}]}}")
}

/// Result of inspecting one scene document without rendering it.
///
/// `predicted_frames` is the exact number of output frame indices declared by
/// a valid scene. It is `None` when validation fails because a partial or
/// unsafe scene must not be rendered. Diagnostics are stable v1 objects and
/// use error severity for every scene validation failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SceneInspection {
    valid: bool,
    predicted_frames: Option<u32>,
    diagnostics: Vec<Diagnostic>,
}

impl SceneInspection {
    /// Whether the input passed scene parsing and validation.
    pub fn valid(&self) -> bool {
        self.valid
    }

    /// Predicted output frame count for a valid scene, or `None` for invalid input.
    pub fn predicted_frames(&self) -> Option<u32> {
        self.predicted_frames
    }

    /// Validation diagnostics in deterministic order.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Serialize this scene inspection using the stable v1 report order:
    /// `version`, `valid`, `predicted_frames`, then `diagnostics`.
    pub fn to_json(&self) -> String {
        let predicted_frames = self
            .predicted_frames
            .map(|frames| frames.to_string())
            .unwrap_or_else(|| "null".to_string());
        let diagnostics = self
            .diagnostics
            .iter()
            .map(Diagnostic::to_json)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"version\":{SCHEMA_VERSION},\"valid\":{},\"predicted_frames\":{predicted_frames},\"diagnostics\":[{diagnostics}]}}",
            self.valid
        )
    }
}

/// Largest timeline inspected at every frame. Longer timelines use cue frames
/// collected from keyframes and group timing boundaries so analysis stays bounded.
const EXHAUSTIVE_FRAME_LIMIT: u32 = 1024;

fn interpolate_f64(start_value: f64, end_value: f64, span: u32, elapsed: u32) -> f64 {
    let weighted = start_value * f64::from(span - elapsed) + end_value * f64::from(elapsed);
    if weighted.is_finite() {
        let result = weighted / f64::from(span);
        if result.is_finite() {
            return result;
        }
    }
    let t = f64::from(elapsed) / f64::from(span);
    start_value * (1.0 - t) + end_value * t
}

fn integer_coordinate(value: f64) -> Option<i32> {
    if value.fract() == 0.0 && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        Some(value as i32)
    } else {
        None
    }
}

/// Sample a scene-validated track without repeating validation. Scene parsing
/// already guarantees strictly increasing frames and finite values, so lookup
/// can use binary search even for dense baked animation.
fn sample_validated(keys: &[(u32, f64)], frame: u32) -> f64 {
    if frame <= keys[0].0 {
        return keys[0].1;
    }
    if frame >= keys[keys.len() - 1].0 {
        return keys[keys.len() - 1].1;
    }
    let next = keys.partition_point(|(key_frame, _)| *key_frame <= frame);
    if keys[next - 1].0 == frame {
        return keys[next - 1].1;
    }
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    interpolate_f64(
        start_value,
        end_value,
        end_frame - start_frame,
        frame - start_frame,
    )
}

fn snap_origin_value(value: f64) -> Option<i32> {
    let floored = value.floor();
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&floored) {
        Some(floored as i32)
    } else {
        None
    }
}

/// Snap an animated rectangle origin using the renderer's round-down rule.
/// Integer endpoint interpolation is exact so a mathematically integral sample
/// does not drift across a pixel boundary through f64 rounding.
fn snap_origin_validated(keys: &[(u32, f64)], frame: u32) -> Option<i32> {
    if frame <= keys[0].0 {
        return snap_origin_value(keys[0].1);
    }
    if frame >= keys[keys.len() - 1].0 {
        return snap_origin_value(keys[keys.len() - 1].1);
    }
    let next = keys.partition_point(|(key_frame, _)| *key_frame <= frame);
    if keys[next - 1].0 == frame {
        return snap_origin_value(keys[next - 1].1);
    }
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    if let (Some(start), Some(end)) = (
        integer_coordinate(start_value),
        integer_coordinate(end_value),
    ) {
        let span = i128::from(end_frame - start_frame);
        let elapsed = i128::from(frame - start_frame);
        let start = i128::from(start);
        let delta = i128::from(end) - start;
        let floored = (start * span + delta * elapsed).div_euclid(span);
        if floored >= i128::from(i32::MIN) && floored <= i128::from(i32::MAX) {
            return Some(floored as i32);
        }
        return None;
    }
    snap_origin_value(sample_validated(keys, frame))
}

fn animated_value(
    keys: &std::collections::BTreeMap<String, crate::scene::Keyframes>,
    property: &str,
    base: f64,
    frame: u32,
) -> f64 {
    keys.get(property)
        .map(|track| sample_validated(track, frame))
        .unwrap_or(base)
}

fn animated_origin(
    keys: &std::collections::BTreeMap<String, crate::scene::Keyframes>,
    property: &str,
    base: f64,
    frame: u32,
) -> Option<i32> {
    match keys.get(property) {
        Some(track) => snap_origin_validated(track, frame),
        None => snap_origin_value(base),
    }
}

const REPEAT_CUE_CYCLES: u32 = 16;

fn insert_scene_cue(cues: &mut std::collections::BTreeSet<u32>, frames: u32, frame: i128) {
    if frame >= 0 && frame < i128::from(frames) {
        cues.insert(frame as u32);
    }
}

fn insert_local_cue(
    cues: &mut std::collections::BTreeSet<u32>,
    frames: u32,
    local_frame: u32,
    time_offset: i128,
    repeat: Option<SceneRepeatCopy>,
) {
    if let Some(repeat) = repeat {
        if local_frame < repeat.start {
            insert_scene_cue(cues, frames, i128::from(local_frame) + time_offset);
            return;
        }
        if local_frame < repeat.end {
            let duration = repeat.end - repeat.start;
            let phase = local_frame - repeat.start;
            let duration = i128::from(duration);
            let first_at_cycle_zero = i128::from(repeat.start) + i128::from(phase) + time_offset;
            let first_cycle = if first_at_cycle_zero < 0 {
                ((-first_at_cycle_zero) + duration - 1) / duration
            } else {
                0
            };
            for cycle in first_cycle..first_cycle + i128::from(REPEAT_CUE_CYCLES) {
                let scene_frame = first_at_cycle_zero + cycle * duration;
                if scene_frame >= i128::from(frames) {
                    break;
                }
                insert_scene_cue(cues, frames, scene_frame);
            }
        }
        return;
    }
    insert_scene_cue(cues, frames, i128::from(local_frame) + time_offset);
}

#[derive(Clone, Copy)]
struct SceneRepeatCopy {
    start: u32,
    end: u32,
}

fn insert_track_cues(
    cues: &mut std::collections::BTreeSet<u32>,
    frames: u32,
    keys: &std::collections::BTreeMap<String, crate::scene::Keyframes>,
    time_offset: i128,
    repeat: Option<SceneRepeatCopy>,
) {
    for track in keys.values() {
        for (frame, _) in track {
            insert_local_cue(cues, frames, *frame, time_offset, repeat);
        }
    }
}

/// Collect scene-frame candidates from local keyframes and group activation
/// boundaries. Offsets compose exactly without repeats. With repeats we emit a
/// bounded number of cycle occurrences; regular baseline samples below cover
/// later cycles without unbounded work.
fn collect_cues(
    nodes: &[Node],
    frames: u32,
    cues: &mut std::collections::BTreeSet<u32>,
    time_offset: i128,
    activation_delay: i128,
    repeat_context: Option<SceneRepeatCopy>,
) {
    for node in nodes {
        let (keys, children) = match node {
            Node::Rect(node) => (&node.keys, &[][..]),
            Node::Circle(node) => (&node.keys, &[][..]),
            Node::Image(node) => (&node.keys, &[][..]),
            Node::Text(node) => (&node.keys, &[][..]),
            Node::Group(node) => (&node.keys, &node.children[..]),
        };
        insert_track_cues(cues, frames, keys, time_offset, repeat_context);
        if let Node::Group(group) = node {
            let child_offset = time_offset + i128::from(group.offset);
            let child_activation = activation_delay + i128::from(group.offset.max(0));
            insert_scene_cue(cues, frames, child_activation);
            let child_repeat = group.repeat.map(|repeat| SceneRepeatCopy {
                start: repeat.start,
                end: repeat.end,
            });
            if let Some(repeat) = child_repeat {
                for local in [repeat.start, repeat.end.saturating_sub(1)] {
                    insert_local_cue(cues, frames, local, child_offset, Some(repeat));
                }
            }
            collect_cues(
                children,
                frames,
                cues,
                child_offset,
                child_activation,
                child_repeat,
            );
        }
    }
}

fn candidate_frames(scene: &Scene) -> Vec<u32> {
    if scene.frames <= EXHAUSTIVE_FRAME_LIMIT {
        return (0..scene.frames).collect();
    }
    let mut cues = std::collections::BTreeSet::from([0, scene.frames - 1]);
    let samples = EXHAUSTIVE_FRAME_LIMIT;
    for index in 0..samples {
        let frame =
            (u128::from(index) * u128::from(scene.frames - 1) / u128::from(samples - 1)) as u32;
        cues.insert(frame);
    }
    collect_cues(&scene.nodes, scene.frames, &mut cues, 0, 0, None);
    cues.into_iter()
        .filter(|frame| *frame < scene.frames)
        .collect()
}

fn text_shape(node: &crate::scene::TextNode, frame: u32) -> Option<FloatRect> {
    let x = animated_value(&node.keys, "x", node.x, frame);
    let y = animated_value(&node.keys, "y", node.y, frame);
    let size = animated_value(&node.keys, "size", node.size, frame);
    let explicit_width = node
        .width
        .map(|width| animated_value(&node.keys, "width", width, frame));
    if explicit_width == Some(0.0) || node.text.is_empty() {
        return FloatRect::new(x, y, 0.0, 0.0).ok();
    }
    let alignment = match node.align {
        TextAlign::Left => TextAlignment::Left,
        TextAlign::Center => TextAlignment::Center,
        TextAlign::Right => TextAlignment::Right,
    };
    let wrap_width = explicit_width.map(|width| {
        let unscaled = (width / size).floor().max(1.0);
        if unscaled >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            unscaled as u32
        }
    });
    let layout = layout_text(&node.text, wrap_width, alignment).ok()?;
    let width = explicit_width.unwrap_or(layout.max_advance_width as f64 * size);
    let height = layout.height as f64 * size;
    FloatRect::new(x, y, width, height).ok()
}

fn leaf_shape(node: &Node, frame: u32) -> Option<(FloatRect, &'static str)> {
    match node {
        Node::Rect(node) => {
            let x = animated_origin(&node.keys, "x", node.x, frame)?;
            let y = animated_origin(&node.keys, "y", node.y, frame)?;
            let width = animated_value(&node.keys, "width", node.width, frame)
                .floor()
                .max(0.0);
            let height = animated_value(&node.keys, "height", node.height, frame)
                .floor()
                .max(0.0);
            FloatRect::new(f64::from(x), f64::from(y), width, height)
                .ok()
                .map(|rect| (rect, "x"))
        }
        Node::Circle(node) => {
            let x = animated_value(&node.keys, "x", node.x, frame);
            let y = animated_value(&node.keys, "y", node.y, frame);
            let radius = animated_value(&node.keys, "radius", node.radius, frame);
            FloatRect::new(x - radius, y - radius, radius * 2.0, radius * 2.0)
                .ok()
                .map(|rect| (rect, "radius"))
        }
        Node::Image(node) => {
            let x = animated_value(&node.keys, "x", node.x, frame);
            let y = animated_value(&node.keys, "y", node.y, frame);
            let width = animated_value(&node.keys, "width", node.width, frame);
            let height = animated_value(&node.keys, "height", node.height, frame);
            FloatRect::new(x, y, width, height)
                .ok()
                .map(|rect| (rect, "x"))
        }
        Node::Text(node) => text_shape(node, frame).map(|rect| (rect, "text")),
        Node::Group(_) => None,
    }
}

fn clipped_diagnostic(
    node: &Node,
    node_path: &str,
    field: &str,
    frame: u32,
    completely: bool,
) -> Diagnostic {
    let hint = if completely {
        format!(
            "Move the node inside the canvas or adjust group timing/clip; it is completely outside the visible area at frame {frame}"
        )
    } else {
        format!(
            "Move or resize the node, or enlarge its clip; part of it is clipped at frame {frame}"
        )
    };
    Diagnostic::warning(
        codes::CLIPPED_CONTENT,
        Some(node.id()),
        &format!("$.{node_path}.{field}"),
        Some(frame),
        &hint,
    )
    .expect("constructed clipped-content diagnostic must be valid")
}

fn missing_asset_diagnostic(
    node_id: &str,
    node_path: &str,
    source: &str,
    frame: u32,
) -> Diagnostic {
    Diagnostic::error(
        codes::MISSING_ASSET,
        Some(node_id),
        &format!("$.{node_path}.source"),
        Some(frame),
        &format!(
            "Create the asset at project-relative path {source:?}; the image is missing at frame {frame}"
        ),
    )
    .expect("constructed missing-asset diagnostic must be valid")
}

#[allow(clippy::too_many_arguments)]
fn inspect_nodes_at_frame(
    nodes: &[Node],
    context: &GroupTransformContext,
    frame: u32,
    report_frame: u32,
    path_prefix: &str,
    assets: Option<&ImageAssetCache>,
    clipped: &mut HashSet<String>,
    missing: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (index, node) in nodes.iter().enumerate() {
        let node_path = format!("{path_prefix}[{index}]");
        if let Node::Image(image) = node {
            if let Some(assets) = assets {
                if missing.insert(image.id.clone())
                    && assets.resolve_asset_path(&image.source).is_err()
                {
                    diagnostics.push(missing_asset_diagnostic(
                        &image.id,
                        &node_path,
                        &image.source,
                        report_frame,
                    ));
                }
            }
        }
        if let Some((shape, field)) = leaf_shape(node, frame) {
            if !clipped.contains(node.id()) && !shape.is_empty() {
                if let Ok(full_bounds) = shape.transformed_bounds(context.local_to_root()) {
                    if let Ok(visible_bounds) = context.child_bounds(&shape) {
                        let completely = visible_bounds.is_none();
                        let partial = visible_bounds.is_some_and(|visible| visible != full_bounds);
                        if completely || partial {
                            clipped.insert(node.id().to_string());
                            diagnostics.push(clipped_diagnostic(
                                node,
                                &node_path,
                                field,
                                report_frame,
                                completely,
                            ));
                        }
                    }
                }
            }
        }
        if let Node::Group(group) = node {
            let x = animated_value(&group.keys, "x", group.x, frame);
            let y = animated_value(&group.keys, "y", group.y, frame);
            let width = animated_value(&group.keys, "width", group.width, frame);
            let height = animated_value(&group.keys, "height", group.height, frame);
            let Ok(group_context) =
                context.enter_group(x, y, width, height, group.transform.as_ref())
            else {
                continue;
            };
            let time = GroupTimeTransform::new(
                group.offset,
                group.repeat.map(|repeat| {
                    RepeatRange::new(repeat.start, repeat.end)
                        .expect("scene validation rejects invalid repeat ranges")
                }),
            );
            let Ok(Some(child_frame)) = time.local_frame(frame) else {
                continue;
            };
            inspect_nodes_at_frame(
                &group.children,
                &group_context,
                child_frame,
                report_frame,
                &format!("{node_path}.children"),
                assets,
                clipped,
                missing,
                diagnostics,
            );
        }
    }
}

fn content_diagnostics(scene: &Scene, assets: Option<&ImageAssetCache>) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut clipped = HashSet::new();
    let mut missing = HashSet::new();
    for frame in candidate_frames(scene) {
        inspect_nodes_at_frame(
            &scene.nodes,
            &GroupTransformContext::root(scene.width, scene.height),
            frame,
            frame,
            "nodes",
            assets,
            &mut clipped,
            &mut missing,
            &mut diagnostics,
        );
    }
    diagnostics
}

fn inspect_scene_inner(input: &str, root: Option<&Path>) -> Result<SceneInspection, String> {
    match crate::scene::parse(input) {
        Ok(scene) => {
            let assets = root.map(ImageAssetCache::new).transpose()?;
            Ok(SceneInspection {
                valid: true,
                predicted_frames: Some(scene.frames),
                diagnostics: content_diagnostics(&scene, assets.as_ref()),
            })
        }
        Err(error) => Ok(SceneInspection {
            valid: false,
            predicted_frames: None,
            diagnostics: vec![scene_error_diagnostic(&error)],
        }),
    }
}

/// Inspect a scene JSON document and report validity, predicted frame count and
/// bounded content lint diagnostics.
///
/// This function never panics on malformed input and never executes scene-controlled
/// code. Clipped or completely hidden content is reported with the first inspected
/// frame index where the condition is observed. Asset existence requires a project
/// root, so this filesystem-independent entry point performs geometry and timing
/// diagnostics but does not emit missing-file diagnostics. Timelines up to 1024
/// frames are inspected exhaustively; longer timelines use keyframe and group-timing
/// cue frames to keep inspection bounded.
pub fn inspect_scene(input: &str) -> SceneInspection {
    inspect_scene_inner(input, None).expect("filesystem-independent scene inspection cannot fail")
}

/// Inspect a scene using a project root for image asset existence checks.
///
/// Image sources remain project-relative and are canonicalized by the image lane.
/// A missing or unreachable asset produces a `missing-asset` error diagnostic at
/// the first active inspected frame. Errors creating the project-root cache are
/// returned to the caller rather than being represented as scene validation errors.
pub fn inspect_scene_in_project(
    input: &str,
    root: impl AsRef<Path>,
) -> Result<SceneInspection, String> {
    inspect_scene_inner(input, Some(root.as_ref()))
}

/// Convenience wrapper returning the stable serialized scene inspection report.
pub fn inspect_scene_json(input: &str) -> String {
    inspect_scene(input).to_json()
}

fn scene_error_diagnostic(error: &str) -> Diagnostic {
    let (field, detail) = split_scene_error(error);
    let path = scene_error_path(field, detail);
    let code = if detail == "unknown field" {
        codes::INVALID_FIELD
    } else if matches!(field, "scene" | "scene json" | "version") {
        codes::INVALID_SCENE
    } else if is_scene_resource_limit(field, detail) {
        codes::RESOURCE_LIMIT
    } else {
        codes::INVALID_FIELD
    };
    let action = match code {
        codes::INVALID_SCENE => "Provide a valid scene v1 JSON document",
        codes::RESOURCE_LIMIT => "Reduce the value within the documented scene limits",
        _ => "Correct the identified scene field",
    };
    let hint = if detail.is_empty() {
        format!("{action} at {path}")
    } else {
        format!("{action} at {path}: {detail}")
    };
    Diagnostic::error(code, None, &path, None, &hint)
        .expect("scene validation errors must map to stable diagnostics")
}

fn is_scene_resource_limit(field: &str, detail: &str) -> bool {
    let prefix = match field {
        "width" => "scene width ",
        "height" => "scene height ",
        "width,height" => "scene pixels ",
        _ => return false,
    };
    detail.starts_with(prefix) && detail.contains(" exceeds maximum ")
}

fn split_scene_error(error: &str) -> (&str, &str) {
    if let Some(field) = error.strip_suffix(": unknown field") {
        return (field, "unknown field");
    }
    if let Some(field) = error.strip_suffix(": unsupported animated property") {
        return (field, "unsupported animated property");
    }
    error
        .split_once(':')
        .map(|(field, detail)| (field, detail.trim()))
        .unwrap_or(("scene", error))
}

fn scene_error_path(field: &str, detail: &str) -> String {
    if detail == "unknown field" || detail == "unsupported animated property" {
        if field.is_empty() {
            "$".to_string()
        } else {
            format!("$.{field}")
        }
    } else if field.is_empty()
        || field == "scene"
        || field == "scene json"
        || (field == "width,height" && is_scene_resource_limit(field, detail))
    {
        "$".to_string()
    } else {
        format!("$.{field}")
    }
}

fn validate_code(code: &str) -> Result<(), String> {
    if code.is_empty() {
        return Err("code must be non-empty".to_string());
    }
    let mut previous_dash = true;
    for byte in code.bytes() {
        let valid = byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        if !valid {
            return Err(format!(
                "code {code:?} must use lowercase ASCII letters, digits and dashes"
            ));
        }
        if byte == b'-' && previous_dash {
            return Err(format!("code {code:?} has an empty dash-separated segment"));
        }
        previous_dash = byte == b'-';
    }
    if previous_dash {
        return Err(format!("code {code:?} must not end with a dash"));
    }
    Ok(())
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ch if ch < '\u{20}' => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}
