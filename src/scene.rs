//! Versioned scene types and JSON decoding.
//!
//! Scene v1 is a small painter-order document. This lane owns its JSON shape
//! and validation. Parsing uses serde, but exposes stable field-path errors for
//! validation failures instead of depending on input line numbers.

use std::collections::{BTreeMap, HashSet};

/// Keyframes for one numeric property as `(frame, value)` pairs.
pub type Keyframes = Vec<(u32, f64)>;

/// The root v1 scene document.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u32,
    pub background: String,
    /// Nodes in painter order: later nodes paint over earlier nodes.
    pub nodes: Vec<Node>,
}

/// Node kinds supported by scene v1.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NodeKind {
    Rect,
}

/// A v1 rectangle node.
#[derive(Clone, Debug, PartialEq)]
pub struct RectNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fill: String,
    pub keys: BTreeMap<String, Keyframes>,
}

/// One scene node in painter order.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Rect(RectNode),
}

impl Node {
    /// Stable node identifier.
    pub fn id(&self) -> &str {
        match self {
            Node::Rect(node) => &node.id,
        }
    }

    /// Discriminator for the node representation.
    pub fn kind(&self) -> NodeKind {
        match self {
            Node::Rect(_) => NodeKind::Rect,
        }
    }

    /// Rectangle payload when this node is a rectangle.
    pub fn as_rect(&self) -> Option<&RectNode> {
        match self {
            Node::Rect(node) => Some(node),
        }
    }
}

fn join_path(base: &str, key: &str) -> String {
    if base.is_empty() {
        key.to_string()
    } else {
        format!("{base}.{key}")
    }
}

fn object_at<'a>(
    value: &'a serde_json::Value,
    path: &str,
) -> Result<&'a serde_json::Map<String, serde_json::Value>, String> {
    value.as_object().ok_or_else(|| {
        if path.is_empty() {
            "scene: expected a JSON object".to_string()
        } else {
            format!("{path}: expected a JSON object")
        }
    })
}

fn required<'a>(
    object: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
    base: &str,
) -> Result<&'a serde_json::Value, String> {
    object
        .get(key)
        .ok_or_else(|| format!("{}: missing required field", join_path(base, key)))
}

fn reject_unknown_fields(
    object: &serde_json::Map<String, serde_json::Value>,
    allowed: &[&str],
    base: &str,
) -> Result<(), String> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{}: unknown field", join_path(base, key)));
        }
    }
    Ok(())
}

fn string_at(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    base: &str,
) -> Result<String, String> {
    let path = join_path(base, key);
    required(object, key, base)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{path}: expected a string"))
}

fn u32_at(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    base: &str,
) -> Result<u32, String> {
    let path = join_path(base, key);
    let value = required(object, key, base)?
        .as_u64()
        .ok_or_else(|| format!("{path}: expected an unsigned integer"))?;
    u32::try_from(value).map_err(|_| format!("{path}: integer {value} exceeds u32"))
}

fn f64_at(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    base: &str,
) -> Result<f64, String> {
    let path = join_path(base, key);
    let value = required(object, key, base)?
        .as_f64()
        .ok_or_else(|| format!("{path}: expected a number"))?;
    finite(value, &path)
}

fn finite(value: f64, path: &str) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{path}: value must be finite"))
    }
}

fn parse_keyframes(
    value: &serde_json::Value,
    frames: u32,
    node_path: &str,
) -> Result<BTreeMap<String, Keyframes>, String> {
    let keys_path = join_path(node_path, "keys");
    let keys = object_at(value, &keys_path)?;
    let mut decoded = BTreeMap::new();
    for (property, track_value) in keys {
        if !matches!(property.as_str(), "x" | "y" | "width" | "height") {
            return Err(format!(
                "{keys_path}.{property}: unsupported animated property"
            ));
        }
        let property_path = format!("{keys_path}.{property}");
        let entries = track_value
            .as_array()
            .ok_or_else(|| format!("{property_path}: expected an array of keyframes"))?;
        if entries.is_empty() {
            return Err(format!("{property_path}: keyframe track must not be empty"));
        }
        let mut track = Vec::with_capacity(entries.len());
        let mut previous = None;
        for (index, entry) in entries.iter().enumerate() {
            let path = format!("{property_path}[{index}]");
            let pair = entry
                .as_array()
                .ok_or_else(|| format!("{path}: expected [frame, value]"))?;
            if pair.len() != 2 {
                return Err(format!("{path}: expected exactly [frame, value]"));
            }
            let frame_value = pair[0]
                .as_u64()
                .ok_or_else(|| format!("{path}[0]: expected an unsigned integer frame"))?;
            let frame = u32::try_from(frame_value)
                .map_err(|_| format!("{path}[0]: frame {frame_value} exceeds u32"))?;
            let value = pair[1]
                .as_f64()
                .ok_or_else(|| format!("{path}[1]: expected a number"))?;
            if !value.is_finite() {
                return Err(format!("{path}[1]: keyframe value must be finite"));
            }
            if frame >= frames {
                return Err(format!("{path}: frame {frame} is outside 0..{frames}"));
            }
            if let Some(previous_frame) = previous {
                if frame <= previous_frame {
                    return Err(format!("{path}: keyframe frames must strictly increase"));
                }
            }
            previous = Some(frame);
            track.push((frame, value));
        }
        decoded.insert(property.clone(), track);
    }
    Ok(decoded)
}

/// Parse and validate a v1 scene JSON document.
///
/// Validation rejects positional arrays, unknown fields, unsupported versions,
/// zero scene dimensions or frame counts, fps outside `1..=240`, unknown node
/// kinds with their field path, duplicate IDs, negative rectangle dimensions,
/// non-finite numeric values, unsupported animated properties, empty or
/// unordered keyframe tracks, and keyframes outside the scene frame range.
/// Colors are retained as strings; color syntax validation belongs to a later
/// scene-limits card.
pub fn parse(input: &str) -> Result<Scene, String> {
    let value: serde_json::Value =
        serde_json::from_str(input).map_err(|err| format!("scene json: {err}"))?;
    let root = object_at(&value, "")?;

    let version = u32_at(root, "version", "")?;
    if version != 1 {
        return Err(format!(
            "version: unsupported scene version {version}; expected 1"
        ));
    }
    reject_unknown_fields(
        root,
        &[
            "version",
            "width",
            "height",
            "fps",
            "frames",
            "background",
            "nodes",
        ],
        "",
    )?;

    let width = u32_at(root, "width", "")?;
    let height = u32_at(root, "height", "")?;
    let fps = u32_at(root, "fps", "")?;
    let frames = u32_at(root, "frames", "")?;
    let background = string_at(root, "background", "")?;
    if width == 0 {
        return Err("width: scene width must be greater than zero".to_string());
    }
    if height == 0 {
        return Err("height: scene height must be greater than zero".to_string());
    }
    if !(1..=240).contains(&fps) {
        return Err(format!("fps: expected 1..=240, got {fps}"));
    }
    if frames == 0 {
        return Err("frames: scene frame count must be greater than zero".to_string());
    }

    let nodes_value = required(root, "nodes", "")?;
    let node_values = nodes_value
        .as_array()
        .ok_or_else(|| "nodes: expected an array".to_string())?;
    let mut seen = HashSet::new();
    let mut nodes = Vec::with_capacity(node_values.len());
    for (index, node_value) in node_values.iter().enumerate() {
        let path = format!("nodes[{index}]");
        let node_object = object_at(node_value, &path)?;
        let kind = string_at(node_object, "kind", &path)?;
        if kind != "rect" {
            return Err(format!(
                "{path}.kind: unknown node kind {kind:?}; expected \"rect\""
            ));
        }
        reject_unknown_fields(
            node_object,
            &["id", "kind", "x", "y", "width", "height", "fill", "keys"],
            &path,
        )?;

        let id = string_at(node_object, "id", &path)?;
        if id.is_empty() {
            return Err(format!("{path}.id: node id must not be empty"));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("{path}.id: duplicate node id {id:?}"));
        }
        let x = f64_at(node_object, "x", &path)?;
        let y = f64_at(node_object, "y", &path)?;
        let width = f64_at(node_object, "width", &path)?;
        let height = f64_at(node_object, "height", &path)?;
        if width < 0.0 {
            return Err(format!("{path}.width: width must be non-negative"));
        }
        if height < 0.0 {
            return Err(format!("{path}.height: height must be non-negative"));
        }
        let fill = string_at(node_object, "fill", &path)?;
        let keys = match node_object.get("keys") {
            Some(value) => parse_keyframes(value, frames, &path)?,
            None => BTreeMap::new(),
        };
        nodes.push(Node::Rect(RectNode {
            id,
            x,
            y,
            width,
            height,
            fill,
            keys,
        }));
    }

    Ok(Scene {
        width,
        height,
        fps,
        frames,
        background,
        nodes,
    })
}
