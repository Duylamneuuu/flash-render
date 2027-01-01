//! Versioned scene types and JSON decoding.
//!
//! Scene v1 is a small painter-order document. This lane owns its JSON shape
//! and validation. Parsing uses serde, but exposes stable field-path errors for
//! validation failures instead of depending on input line numbers.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneWire {
    version: u32,
    width: u32,
    height: u32,
    fps: u32,
    frames: u32,
    background: String,
    nodes: Vec<NodeWire>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeWire {
    id: String,
    kind: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    fill: String,
    #[serde(default)]
    keys: BTreeMap<String, Keyframes>,
}

fn finite(value: f64, path: &str) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{path}: value must be finite"))
    }
}

fn validate_keys(
    keys: &BTreeMap<String, Keyframes>,
    frames: u32,
    node_path: &str,
) -> Result<(), String> {
    for (property, track) in keys {
        if !matches!(property.as_str(), "x" | "y" | "width" | "height") {
            return Err(format!(
                "{node_path}.keys.{property}: unsupported animated property"
            ));
        }
        if track.is_empty() {
            return Err(format!(
                "{node_path}.keys.{property}: keyframe track must not be empty"
            ));
        }
        let mut previous = None;
        for (index, (frame, value)) in track.iter().enumerate() {
            let path = format!("{node_path}.keys.{property}[{index}]");
            if *frame >= frames {
                return Err(format!("{path}: frame {frame} is outside 0..{frames}"));
            }
            if !value.is_finite() {
                return Err(format!("{path}: keyframe value must be finite"));
            }
            if let Some(previous_frame) = previous {
                if *frame <= previous_frame {
                    return Err(format!("{path}: keyframe frames must strictly increase"));
                }
            }
            previous = Some(*frame);
        }
    }
    Ok(())
}

/// Parse and validate a v1 scene JSON document.
///
/// Validation rejects unsupported versions, zero scene dimensions or frame
/// counts, fps outside `1..=240`, unknown node kinds with their field path,
/// duplicate IDs, negative rectangle dimensions, non-finite numeric values,
/// unsupported animated properties, empty or unordered keyframe tracks, and
/// keyframes outside the scene frame range. Colors are retained as strings;
/// color syntax validation belongs to a later scene-limits card.
pub fn parse(input: &str) -> Result<Scene, String> {
    let wire: SceneWire =
        serde_json::from_str(input).map_err(|err| format!("scene json: {err}"))?;
    if wire.version != 1 {
        return Err(format!(
            "version: unsupported scene version {}; expected 1",
            wire.version
        ));
    }
    if wire.width == 0 {
        return Err("width: scene width must be greater than zero".to_string());
    }
    if wire.height == 0 {
        return Err("height: scene height must be greater than zero".to_string());
    }
    if !(1..=240).contains(&wire.fps) {
        return Err(format!("fps: expected 1..=240, got {}", wire.fps));
    }
    if wire.frames == 0 {
        return Err("frames: scene frame count must be greater than zero".to_string());
    }

    let mut seen = HashSet::new();
    let mut nodes = Vec::with_capacity(wire.nodes.len());
    for (index, node) in wire.nodes.into_iter().enumerate() {
        let path = format!("nodes[{index}]");
        if node.id.is_empty() {
            return Err(format!("{path}.id: node id must not be empty"));
        }
        if !seen.insert(node.id.clone()) {
            return Err(format!("{path}.id: duplicate node id {:?}", node.id));
        }
        if node.kind != "rect" {
            return Err(format!(
                "{path}.kind: unknown node kind {:?}; expected \"rect\"",
                node.kind
            ));
        }
        let x = finite(node.x, &format!("{path}.x"))?;
        let y = finite(node.y, &format!("{path}.y"))?;
        let width = finite(node.width, &format!("{path}.width"))?;
        let height = finite(node.height, &format!("{path}.height"))?;
        if width < 0.0 {
            return Err(format!("{path}.width: width must be non-negative"));
        }
        if height < 0.0 {
            return Err(format!("{path}.height: height must be non-negative"));
        }
        validate_keys(&node.keys, wire.frames, &path)?;
        nodes.push(Node::Rect(RectNode {
            id: node.id,
            x,
            y,
            width,
            height,
            fill: node.fill,
            keys: node.keys,
        }));
    }

    Ok(Scene {
        width: wire.width,
        height: wire.height,
        fps: wire.fps,
        frames: wire.frames,
        background: wire.background,
        nodes,
    })
}
