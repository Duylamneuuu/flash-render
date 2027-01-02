//! Versioned scene types and JSON decoding.
//!
//! Scene v1 is a small painter-order document. This lane owns its JSON shape
//! and validation. Parsing stays dependency-free inside this lane and exposes
//! stable field-path errors for validation failures instead of depending on
//! input line numbers.

use crate::canvas::{MAX_AXIS, MAX_PIXELS};
use crate::color::parse_hex;
use crate::geometry::AffineTransform;
use std::collections::{BTreeMap, HashSet};

/// Maximum number of nested group levels, counting a root-level group as one.
pub const MAX_GROUP_DEPTH: usize = 8;

/// Published JSON Schema for the structural shape of scene format v1.
///
/// The schema is embedded from `docs/scene/v1.schema.json` so downstream
/// agents can inspect the exact document shipped with this crate. It is a
/// structural compatibility contract; [`parse`] remains the authoritative
/// validator for semantic limits listed in the schema description.
pub const SCENE_V1_SCHEMA_JSON: &str = include_str!("../docs/scene/v1.schema.json");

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
    Circle,
    Image,
    Text,
    Group,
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

/// A v1 circle node. `x` and `y` are the center in local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct CircleNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub fill: String,
    pub keys: BTreeMap<String, Keyframes>,
}

/// A v1 image node. `source` is a portable project-relative asset path and
/// `(width, height)` is the destination box in local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub source: String,
    pub keys: BTreeMap<String, Keyframes>,
}

/// Horizontal text alignment inside an optional wrapping width.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// A v1 diagnostic-text node. `x` and `y` are the top-left pen position.
/// `size` is a positive scale where `1.0` is the deterministic bitmap font's
/// natural size. `width` is an optional wrapping box in local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct TextNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub fill: String,
    pub size: f64,
    pub width: Option<f64>,
    pub align: TextAlign,
    pub keys: BTreeMap<String, Keyframes>,
}

/// Blend mode used when compositing a group into its parent.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GroupBlendMode {
    SourceOver,
    Multiply,
}

/// A half-open group-local repeat frame range.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SceneRepeat {
    pub start: u32,
    pub end: u32,
}

/// A v1 group node. Children are in painter order inside a local coordinate
/// system. The optional affine transform applies to child coordinates first;
/// the group's `x`/`y` translation is then applied. `width` and `height` are
/// the local end-exclusive clip box. `offset` and `repeat` describe the
/// group-local timeline; rendering and evaluation belong to later lanes.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub opacity: f64,
    pub blend: GroupBlendMode,
    pub offset: i64,
    pub repeat: Option<SceneRepeat>,
    pub transform: Option<AffineTransform>,
    pub children: Vec<Node>,
    pub keys: BTreeMap<String, Keyframes>,
}

/// One scene node in painter order.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Rect(RectNode),
    Circle(CircleNode),
    Image(ImageNode),
    Text(TextNode),
    Group(GroupNode),
}

impl Node {
    /// Stable node identifier.
    pub fn id(&self) -> &str {
        match self {
            Node::Rect(node) => &node.id,
            Node::Circle(node) => &node.id,
            Node::Image(node) => &node.id,
            Node::Text(node) => &node.id,
            Node::Group(node) => &node.id,
        }
    }

    /// Discriminator for the node representation.
    pub fn kind(&self) -> NodeKind {
        match self {
            Node::Rect(_) => NodeKind::Rect,
            Node::Circle(_) => NodeKind::Circle,
            Node::Image(_) => NodeKind::Image,
            Node::Text(_) => NodeKind::Text,
            Node::Group(_) => NodeKind::Group,
        }
    }

    /// Rectangle payload when this node is a rectangle.
    pub fn as_rect(&self) -> Option<&RectNode> {
        match self {
            Node::Rect(node) => Some(node),
            _ => None,
        }
    }

    /// Circle payload when this node is a circle.
    pub fn as_circle(&self) -> Option<&CircleNode> {
        match self {
            Node::Circle(node) => Some(node),
            _ => None,
        }
    }

    /// Image payload when this node is an image.
    pub fn as_image(&self) -> Option<&ImageNode> {
        match self {
            Node::Image(node) => Some(node),
            _ => None,
        }
    }

    /// Text payload when this node is text.
    pub fn as_text(&self) -> Option<&TextNode> {
        match self {
            Node::Text(node) => Some(node),
            _ => None,
        }
    }

    /// Group payload when this node is a group.
    pub fn as_group(&self) -> Option<&GroupNode> {
        match self {
            Node::Group(node) => Some(node),
            _ => None,
        }
    }
}

const SCENE_FNV_OFFSET: u64 = 0xcbf29ce484222325;
const SCENE_FNV_PRIME: u64 = 0x100000001b3;

struct StableFingerprint(u64);

impl StableFingerprint {
    fn new(domain: &[u8]) -> Self {
        let mut fingerprint = StableFingerprint(SCENE_FNV_OFFSET);
        fingerprint.bytes(domain);
        fingerprint
    }

    fn raw(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(SCENE_FNV_PRIME);
        }
    }

    fn len(&mut self, len: usize) {
        self.raw(&(len as u64).to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.len(bytes.len());
        self.raw(bytes);
    }

    fn string(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.raw(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.raw(&value.to_le_bytes());
    }

    fn i64(&mut self, value: i64) {
        self.raw(&value.to_le_bytes());
    }

    fn f64(&mut self, value: f64) {
        // Numeric comparisons in the scene model treat positive and negative
        // zero as equal, so the canonical fingerprint does as well.
        let value = if value == 0.0 { 0.0 } else { value };
        self.raw(&value.to_bits().to_le_bytes());
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn fingerprint_keys(keys: &BTreeMap<String, Keyframes>, fingerprint: &mut StableFingerprint) {
    fingerprint.len(keys.len());
    for (property, track) in keys {
        fingerprint.string(property);
        fingerprint.len(track.len());
        for (frame, value) in track {
            fingerprint.u32(*frame);
            fingerprint.f64(*value);
        }
    }
}

fn fingerprint_transform(transform: &AffineTransform, fingerprint: &mut StableFingerprint) {
    for value in [
        transform.a,
        transform.b,
        transform.c,
        transform.d,
        transform.e,
        transform.f,
    ] {
        fingerprint.f64(value);
    }
}

fn fingerprint_node(node: &Node, fingerprint: &mut StableFingerprint) {
    match node {
        Node::Rect(node) => {
            fingerprint.u64(1);
            fingerprint.string(&node.id);
            for value in [node.x, node.y, node.width, node.height] {
                fingerprint.f64(value);
            }
            fingerprint.string(&node.fill);
            fingerprint_keys(&node.keys, fingerprint);
        }
        Node::Circle(node) => {
            fingerprint.u64(2);
            fingerprint.string(&node.id);
            for value in [node.x, node.y, node.radius] {
                fingerprint.f64(value);
            }
            fingerprint.string(&node.fill);
            fingerprint_keys(&node.keys, fingerprint);
        }
        Node::Image(node) => {
            fingerprint.u64(3);
            fingerprint.string(&node.id);
            for value in [node.x, node.y, node.width, node.height] {
                fingerprint.f64(value);
            }
            fingerprint.string(&node.source);
            fingerprint_keys(&node.keys, fingerprint);
        }
        Node::Text(node) => {
            fingerprint.u64(4);
            fingerprint.string(&node.id);
            fingerprint.f64(node.x);
            fingerprint.f64(node.y);
            fingerprint.string(&node.text);
            fingerprint.string(&node.fill);
            fingerprint.f64(node.size);
            match node.width {
                Some(width) => {
                    fingerprint.u64(1);
                    fingerprint.f64(width);
                }
                None => fingerprint.u64(0),
            }
            fingerprint.u64(match node.align {
                TextAlign::Left => 0,
                TextAlign::Center => 1,
                TextAlign::Right => 2,
            });
            fingerprint_keys(&node.keys, fingerprint);
        }
        Node::Group(node) => {
            fingerprint.u64(5);
            fingerprint.string(&node.id);
            for value in [node.x, node.y, node.width, node.height, node.opacity] {
                fingerprint.f64(value);
            }
            fingerprint.u64(match node.blend {
                GroupBlendMode::SourceOver => 0,
                GroupBlendMode::Multiply => 1,
            });
            fingerprint.i64(node.offset);
            match node.repeat {
                Some(repeat) => {
                    fingerprint.u64(1);
                    fingerprint.u32(repeat.start);
                    fingerprint.u32(repeat.end);
                }
                None => fingerprint.u64(0),
            }
            match &node.transform {
                Some(transform) => {
                    fingerprint.u64(1);
                    fingerprint_transform(transform, fingerprint);
                }
                None => fingerprint.u64(0),
            }
            fingerprint.len(node.children.len());
            for child in &node.children {
                fingerprint_node(child, fingerprint);
            }
            fingerprint_keys(&node.keys, fingerprint);
        }
    }
}

/// Stable semantic fingerprint of one root-level layer.
///
/// For a group this fingerprint recursively covers the group's children. A
/// nested edit therefore invalidates the containing root layer, which is the
/// conservative granularity consumed by later cache integration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayerFingerprint {
    id: String,
    kind: NodeKind,
    fingerprint: u64,
}

impl LayerFingerprint {
    /// Stable root-layer identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Root-layer node kind.
    pub fn kind(&self) -> NodeKind {
        self.kind
    }

    /// Canonical semantic fingerprint of the layer.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

/// Versioned semantic identity for a parsed scene.
///
/// Fingerprints are computed from the parsed model rather than JSON text, so
/// whitespace and object-field order do not affect them. The hash is a stable
/// FNV-1a based identity within scene format v1, not a cryptographic proof.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SceneFingerprint {
    settings: u64,
    layers: Vec<LayerFingerprint>,
}

impl SceneFingerprint {
    /// Fingerprint of dimensions, timing and background settings.
    pub fn settings(&self) -> u64 {
        self.settings
    }

    /// Root-layer fingerprints in painter order.
    pub fn layers(&self) -> &[LayerFingerprint] {
        &self.layers
    }
}

/// Compute the stable semantic fingerprint of a valid scene.
///
/// Scenes constructed through [`parse`] have unique node IDs. Like other cache
/// inputs, diffing manually constructed scenes with duplicate IDs is not
/// meaningful and should be rejected by the caller first.
pub fn fingerprint_scene(scene: &Scene) -> SceneFingerprint {
    let mut settings = StableFingerprint::new(b"flash scene settings v1");
    settings.u32(scene.width);
    settings.u32(scene.height);
    settings.u32(scene.fps);
    settings.u32(scene.frames);
    settings.string(&scene.background);

    let layers = scene
        .nodes
        .iter()
        .map(|node| {
            let mut fingerprint = StableFingerprint::new(b"flash scene layer v1");
            fingerprint_node(node, &mut fingerprint);
            LayerFingerprint {
                id: node.id().to_string(),
                kind: node.kind(),
                fingerprint: fingerprint.finish(),
            }
        })
        .collect();

    SceneFingerprint {
        settings: settings.finish(),
        layers,
    }
}

/// Semantic scene difference at conservative root-layer granularity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SceneDiff {
    settings_changed: bool,
    changed: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
    reordered: Vec<String>,
    affected: Vec<String>,
}

impl SceneDiff {
    /// Whether dimensions, fps, frame count or background changed.
    pub fn settings_changed(&self) -> bool {
        self.settings_changed
    }

    /// Existing root layers whose semantic fingerprints changed.
    pub fn changed(&self) -> &[String] {
        &self.changed
    }

    /// Root layers present only in the updated scene.
    pub fn added(&self) -> &[String] {
        &self.added
    }

    /// Root layers present only in the original scene.
    pub fn removed(&self) -> &[String] {
        &self.removed
    }

    /// Existing root layers inside the conservative reordered span.
    pub fn reordered(&self) -> &[String] {
        &self.reordered
    }

    /// Ordered union of every root layer that may be affected.
    ///
    /// A settings change affects every layer in either scene. The order is the
    /// original painter order followed by updated-only layers in their painter
    /// order.
    pub fn affected(&self) -> &[String] {
        &self.affected
    }

    /// Whether the two scenes have the same semantic fingerprint inputs.
    pub fn is_empty(&self) -> bool {
        !self.settings_changed
            && self.changed.is_empty()
            && self.added.is_empty()
            && self.removed.is_empty()
            && self.reordered.is_empty()
    }
}

fn ordered_union(before: &[LayerFingerprint], after: &[LayerFingerprint]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in before
        .iter()
        .map(LayerFingerprint::id)
        .chain(after.iter().map(LayerFingerprint::id))
    {
        if seen.insert(id.to_string()) {
            out.push(id.to_string());
        }
    }
    out
}

fn reorder_span(before: &[LayerFingerprint], after: &[LayerFingerprint]) -> Vec<String> {
    let after_ids: HashSet<&str> = after.iter().map(LayerFingerprint::id).collect();
    let before_ids: HashSet<&str> = before.iter().map(LayerFingerprint::id).collect();
    let before_common: Vec<&str> = before
        .iter()
        .map(LayerFingerprint::id)
        .filter(|id| after_ids.contains(id))
        .collect();
    let after_common: Vec<&str> = after
        .iter()
        .map(LayerFingerprint::id)
        .filter(|id| before_ids.contains(id))
        .collect();
    if before_common == after_common {
        return Vec::new();
    }

    let len = before_common.len();
    let mut first = 0;
    while first < len && before_common[first] == after_common[first] {
        first += 1;
    }
    let mut last = len;
    while last > first && before_common[last - 1] == after_common[last - 1] {
        last -= 1;
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in after_common[first..last]
        .iter()
        .chain(before_common[first..last].iter())
    {
        if seen.insert(*id) {
            out.push((*id).to_string());
        }
    }
    out
}

/// Compare two stable scene fingerprints.
///
/// Reordering is detected from the relative order of root-layer IDs that exist
/// in both scenes. Inserting or removing a layer without changing that relative
/// order is not itself a reorder. When any reorder is present, the conservative
/// affected set covers the smallest leading/trailing mismatch span in both
/// orders.
pub fn diff_scene_fingerprints(before: &SceneFingerprint, after: &SceneFingerprint) -> SceneDiff {
    let settings_changed = before.settings != after.settings;
    let mut changed = Vec::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();

    for layer in &before.layers {
        match after
            .layers
            .iter()
            .find(|candidate| candidate.id() == layer.id())
        {
            Some(updated) if updated.fingerprint() != layer.fingerprint() => {
                changed.push(layer.id().to_string());
            }
            None => removed.push(layer.id().to_string()),
            _ => {}
        }
    }
    for layer in &after.layers {
        if !before
            .layers
            .iter()
            .any(|candidate| candidate.id() == layer.id())
        {
            added.push(layer.id().to_string());
        }
    }

    let reordered = reorder_span(&before.layers, &after.layers);
    let affected = if settings_changed {
        ordered_union(&before.layers, &after.layers)
    } else {
        let wanted: HashSet<&str> = changed
            .iter()
            .chain(&removed)
            .chain(&reordered)
            .chain(&added)
            .map(String::as_str)
            .collect();
        ordered_union(&before.layers, &after.layers)
            .into_iter()
            .filter(|id| wanted.contains(id.as_str()))
            .collect()
    };

    SceneDiff {
        settings_changed,
        changed,
        added,
        removed,
        reordered,
        affected,
    }
}

/// Compare two valid parsed scenes at conservative root-layer granularity.
pub fn diff_scenes(before: &Scene, after: &Scene) -> SceneDiff {
    diff_scene_fingerprints(&fingerprint_scene(before), &fingerprint_scene(after))
}

#[derive(Debug, PartialEq)]
enum JsonValue {
    Null,
    Bool,
    Number {
        value: f64,
        unsigned: Option<u64>,
        signed: Option<i64>,
    },
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            JsonValue::Object(object) => Some(object),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(entries) => Some(entries),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(value) => Some(value),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            JsonValue::Number { unsigned, .. } => *unsigned,
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number { value, .. } => Some(*value),
            _ => None,
        }
    }
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsonParser {
    fn new(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\n' | '\r' | '\t')) {
            self.pos += 1;
        }
    }

    fn error(&self, message: &str) -> String {
        format!("{message} at character {}", self.pos + 1)
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), String> {
        for expected in literal.chars() {
            if self.peek() != Some(expected) {
                return Err(self.error("invalid literal"));
            }
            self.next();
        }
        Ok(())
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > 64 {
            return Err(self.error("JSON nesting is too deep"));
        }
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_object(depth),
            Some('[') => self.parse_array(depth),
            Some('"') => self.parse_string().map(JsonValue::String),
            Some('t') => {
                self.expect_literal("true")?;
                Ok(JsonValue::Bool)
            }
            Some('f') => {
                self.expect_literal("false")?;
                Ok(JsonValue::Bool)
            }
            Some('n') => {
                self.expect_literal("null")?;
                Ok(JsonValue::Null)
            }
            Some('-' | '0'..='9') => self.parse_number(),
            _ => Err(self.error("expected a JSON value")),
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.next();
        let mut object = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.next();
            return Ok(JsonValue::Object(object));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some('"') {
                return Err(self.error("expected an object key"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err(self.error("expected ':' after an object key"));
            }
            self.next();
            let value = self.parse_value(depth + 1)?;
            object.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.next();
                }
                Some('}') => {
                    self.next();
                    return Ok(JsonValue::Object(object));
                }
                _ => return Err(self.error("expected ',' or '}' in object")),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.next();
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.next();
            return Ok(JsonValue::Array(entries));
        }
        loop {
            entries.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.next();
                }
                Some(']') => {
                    self.next();
                    return Ok(JsonValue::Array(entries));
                }
                _ => return Err(self.error("expected ',' or ']' in array")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let digit = self
                .peek()
                .and_then(|ch| ch.to_digit(16))
                .ok_or_else(|| self.error("invalid unicode escape"))?;
            self.next();
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.next() != Some('"') {
            return Err(self.error("expected a string"));
        }
        let mut decoded = String::new();
        loop {
            let ch = self
                .peek()
                .ok_or_else(|| self.error("unterminated string"))?;
            if matches!(ch, '\u{0000}'..='\u{001f}') {
                return Err(self.error("unescaped control character in string"));
            }
            self.next();
            match ch {
                '"' => return Ok(decoded),
                '\\' => {
                    let escaped = self
                        .peek()
                        .ok_or_else(|| self.error("unterminated escape"))?;
                    if !matches!(
                        escaped,
                        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u'
                    ) {
                        return Err(self.error("unsupported string escape"));
                    }
                    self.next();
                    match escaped {
                        '"' => decoded.push('"'),
                        '\\' => decoded.push('\\'),
                        '/' => decoded.push('/'),
                        'b' => decoded.push('\u{0008}'),
                        'f' => decoded.push('\u{000c}'),
                        'n' => decoded.push('\n'),
                        'r' => decoded.push('\r'),
                        't' => decoded.push('\t'),
                        'u' => {
                            let first = self.hex4()?;
                            let scalar = if (0xd800..=0xdbff).contains(&first) {
                                if self.peek() != Some('\\') {
                                    return Err(self.error("unpaired unicode surrogate"));
                                }
                                self.next();
                                if self.peek() != Some('u') {
                                    return Err(self.error("unpaired unicode surrogate"));
                                }
                                self.next();
                                let second = self.hex4()?;
                                if !(0xdc00..=0xdfff).contains(&second) {
                                    return Err(self.error("unpaired unicode surrogate"));
                                }
                                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                            } else if (0xdc00..=0xdfff).contains(&first) {
                                return Err(self.error("unpaired unicode surrogate"));
                            } else {
                                first
                            };
                            let ch = char::from_u32(scalar)
                                .ok_or_else(|| self.error("invalid unicode scalar"))?;
                            decoded.push(ch);
                        }
                        _ => unreachable!("escape was validated before consumption"),
                    }
                }
                _ => decoded.push(ch),
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.next();
        }
        match self.peek() {
            Some('0') => {
                self.next();
            }
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.next();
                }
            }
            _ => return Err(self.error("invalid number")),
        }
        let mut fractional_or_exponent = false;
        if self.peek() == Some('.') {
            fractional_or_exponent = true;
            self.next();
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error("expected digits after decimal point"));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.next();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            fractional_or_exponent = true;
            self.next();
            if matches!(self.peek(), Some('+' | '-')) {
                self.next();
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error("expected digits in exponent"));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.next();
            }
        }
        let raw: String = self.chars[start..self.pos].iter().collect();
        let value: f64 = raw.parse().map_err(|_| self.error("invalid number"))?;
        if !value.is_finite() {
            return Err(self.error("number out of range"));
        }
        let unsigned = if fractional_or_exponent || raw.starts_with('-') {
            None
        } else {
            raw.parse::<u64>().ok()
        };
        let signed = if fractional_or_exponent || !raw.starts_with('-') {
            None
        } else {
            raw.parse::<i64>().ok()
        };
        Ok(JsonValue::Number {
            value,
            unsigned,
            signed,
        })
    }
}

fn parse_json(input: &str) -> Result<JsonValue, String> {
    let mut parser = JsonParser::new(input);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.chars.len() {
        return Err(parser.error("trailing characters after JSON document"));
    }
    Ok(value)
}

fn join_path(base: &str, key: &str) -> String {
    if base.is_empty() {
        key.to_string()
    } else {
        format!("{base}.{key}")
    }
}

fn object_at<'a>(
    value: &'a JsonValue,
    path: &str,
) -> Result<&'a BTreeMap<String, JsonValue>, String> {
    value.as_object().ok_or_else(|| {
        if path.is_empty() {
            "scene: expected a JSON object".to_string()
        } else {
            format!("{path}: expected a JSON object")
        }
    })
}

fn required<'a>(
    object: &'a BTreeMap<String, JsonValue>,
    key: &str,
    base: &str,
) -> Result<&'a JsonValue, String> {
    object
        .get(key)
        .ok_or_else(|| format!("{}: missing required field", join_path(base, key)))
}

fn reject_unknown_fields(
    object: &BTreeMap<String, JsonValue>,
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
    object: &BTreeMap<String, JsonValue>,
    key: &str,
    base: &str,
) -> Result<String, String> {
    let path = join_path(base, key);
    required(object, key, base)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{path}: expected a string"))
}

fn u32_at(object: &BTreeMap<String, JsonValue>, key: &str, base: &str) -> Result<u32, String> {
    let path = join_path(base, key);
    let value = required(object, key, base)?
        .as_u64()
        .ok_or_else(|| format!("{path}: expected an unsigned integer"))?;
    u32::try_from(value).map_err(|_| format!("{path}: integer {value} exceeds u32"))
}

fn f64_at(object: &BTreeMap<String, JsonValue>, key: &str, base: &str) -> Result<f64, String> {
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

fn validate_color(value: &str, path: &str) -> Result<(), String> {
    parse_hex(value)
        .map(|_| ())
        .map_err(|err| format!("{path}: malformed color: {err}"))
}

fn parse_keyframes(
    value: &JsonValue,
    frames: u32,
    node_path: &str,
    allowed_properties: &[&str],
) -> Result<BTreeMap<String, Keyframes>, String> {
    let keys_path = join_path(node_path, "keys");
    let keys = object_at(value, &keys_path)?;
    let mut decoded = BTreeMap::new();
    for (property, track_value) in keys {
        if !allowed_properties.contains(&property.as_str()) {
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
            if matches!(property.as_str(), "width" | "height" | "radius") && value < 0.0 {
                return Err(format!("{path}[1]: keyframe value must be non-negative"));
            }
            if property == "size" && value <= 0.0 {
                return Err(format!("{path}[1]: keyframe value must be positive"));
            }
            if property == "opacity" && !(0.0..=1.0).contains(&value) {
                return Err(format!(
                    "{path}[1]: opacity keyframe value must be in 0..=1"
                ));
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

fn optional_f64_at(
    object: &BTreeMap<String, JsonValue>,
    key: &str,
    base: &str,
) -> Result<Option<f64>, String> {
    match object.get(key) {
        Some(_) => Ok(Some(f64_at(object, key, base)?)),
        None => Ok(None),
    }
}

fn optional_string_at(
    object: &BTreeMap<String, JsonValue>,
    key: &str,
    base: &str,
) -> Result<Option<String>, String> {
    match object.get(key) {
        Some(_) => Ok(Some(string_at(object, key, base)?)),
        None => Ok(None),
    }
}

fn optional_i64_at(
    object: &BTreeMap<String, JsonValue>,
    key: &str,
    base: &str,
) -> Result<Option<i64>, String> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    let path = join_path(base, key);
    match value {
        JsonValue::Number {
            unsigned: Some(unsigned),
            ..
        } => i64::try_from(*unsigned)
            .map(Some)
            .map_err(|_| format!("{path}: integer {unsigned} exceeds i64")),
        JsonValue::Number {
            signed: Some(signed),
            ..
        } => Ok(Some(*signed)),
        _ => Err(format!("{path}: expected an integer")),
    }
}

fn non_negative(value: f64, path: &str, label: &str) -> Result<f64, String> {
    if value < 0.0 {
        Err(format!("{path}: {label} must be non-negative"))
    } else {
        Ok(value)
    }
}

fn positive(value: f64, path: &str, label: &str) -> Result<f64, String> {
    if value <= 0.0 {
        Err(format!("{path}: {label} must be positive"))
    } else {
        Ok(value)
    }
}

fn parse_node_id(
    object: &BTreeMap<String, JsonValue>,
    path: &str,
    seen: &mut HashSet<String>,
) -> Result<String, String> {
    let id = string_at(object, "id", path)?;
    if id.is_empty() {
        return Err(format!("{path}.id: node id must not be empty"));
    }
    if !seen.insert(id.clone()) {
        return Err(format!("{path}.id: duplicate node id {id:?}"));
    }
    Ok(id)
}

fn optional_keys(
    object: &BTreeMap<String, JsonValue>,
    frames: u32,
    path: &str,
    allowed_properties: &[&str],
) -> Result<BTreeMap<String, Keyframes>, String> {
    match object.get("keys") {
        Some(value) => parse_keyframes(value, frames, path, allowed_properties),
        None => Ok(BTreeMap::new()),
    }
}

fn validate_asset_path(source: &str, path: &str) -> Result<(), String> {
    if source.is_empty() {
        return Err(format!("{path}: asset path must not be empty"));
    }
    if source.starts_with('/') || source.starts_with('\\') {
        return Err(format!("{path}: asset path must be relative"));
    }
    if source.contains('\\') {
        return Err(format!(
            "{path}: asset path must use portable '/' separators"
        ));
    }
    if source.contains(':') {
        return Err(format!(
            "{path}: remote URLs and drive-qualified paths are unsupported"
        ));
    }
    if source.chars().any(char::is_control) {
        return Err(format!(
            "{path}: asset path must not contain control characters"
        ));
    }
    for component in source.split('/') {
        if component.is_empty() {
            return Err(format!(
                "{path}: asset path must not contain empty components"
            ));
        }
        if component == "." {
            return Err(format!(
                "{path}: asset path must not contain '.' components"
            ));
        }
        if component == ".." {
            return Err(format!(
                "{path}: asset path must not escape the project root"
            ));
        }
    }
    Ok(())
}

fn parse_text_align(value: Option<String>, path: &str) -> Result<TextAlign, String> {
    match value.as_deref() {
        None | Some("left") => Ok(TextAlign::Left),
        Some("center") => Ok(TextAlign::Center),
        Some("right") => Ok(TextAlign::Right),
        Some(other) => Err(format!(
            "{path}: unsupported text alignment {other:?}; expected left, center or right"
        )),
    }
}

fn parse_group_blend(value: Option<String>, path: &str) -> Result<GroupBlendMode, String> {
    match value.as_deref() {
        None | Some("source-over") => Ok(GroupBlendMode::SourceOver),
        Some("multiply") => Ok(GroupBlendMode::Multiply),
        Some(other) => Err(format!(
            "{path}: unsupported group blend mode {other:?}; expected source-over or multiply"
        )),
    }
}

fn parse_repeat(value: &JsonValue, frames: u32, path: &str) -> Result<SceneRepeat, String> {
    let object = object_at(value, path)?;
    reject_unknown_fields(object, &["start", "end"], path)?;
    let start = u32_at(object, "start", path)?;
    let end = u32_at(object, "end", path)?;
    if end <= start {
        return Err(format!(
            "{path}.end: repeat end {end} must be greater than start {start}"
        ));
    }
    if end > frames {
        return Err(format!(
            "{path}.end: repeat end {end} is outside the {frames}-frame scene timeline"
        ));
    }
    Ok(SceneRepeat { start, end })
}

fn parse_transform(value: &JsonValue, path: &str) -> Result<AffineTransform, String> {
    let object = object_at(value, path)?;
    reject_unknown_fields(object, &["a", "b", "c", "d", "e", "f"], path)?;
    let a = f64_at(object, "a", path)?;
    let b = f64_at(object, "b", path)?;
    let c = f64_at(object, "c", path)?;
    let d = f64_at(object, "d", path)?;
    let e = f64_at(object, "e", path)?;
    let f = f64_at(object, "f", path)?;
    AffineTransform::new(a, b, c, d, e, f)
        .map_err(|err| format!("{path}: invalid affine transform: {err}"))
}

fn parse_node(
    node_value: &JsonValue,
    path: &str,
    frames: u32,
    seen: &mut HashSet<String>,
    group_depth: usize,
) -> Result<Node, String> {
    let node_object = object_at(node_value, path)?;
    let kind = string_at(node_object, "kind", path)?;
    match kind.as_str() {
        "rect" => {
            reject_unknown_fields(
                node_object,
                &["id", "kind", "x", "y", "width", "height", "fill", "keys"],
                path,
            )?;
            let id = parse_node_id(node_object, path, seen)?;
            let x = f64_at(node_object, "x", path)?;
            let y = f64_at(node_object, "y", path)?;
            let width = non_negative(
                f64_at(node_object, "width", path)?,
                &format!("{path}.width"),
                "width",
            )?;
            let height = non_negative(
                f64_at(node_object, "height", path)?,
                &format!("{path}.height"),
                "height",
            )?;
            let fill = string_at(node_object, "fill", path)?;
            validate_color(&fill, &format!("{path}.fill"))?;
            let keys = optional_keys(node_object, frames, path, &["x", "y", "width", "height"])?;
            Ok(Node::Rect(RectNode {
                id,
                x,
                y,
                width,
                height,
                fill,
                keys,
            }))
        }
        "circle" => {
            reject_unknown_fields(
                node_object,
                &["id", "kind", "x", "y", "radius", "fill", "keys"],
                path,
            )?;
            let id = parse_node_id(node_object, path, seen)?;
            let x = f64_at(node_object, "x", path)?;
            let y = f64_at(node_object, "y", path)?;
            let radius = non_negative(
                f64_at(node_object, "radius", path)?,
                &format!("{path}.radius"),
                "radius",
            )?;
            let fill = string_at(node_object, "fill", path)?;
            validate_color(&fill, &format!("{path}.fill"))?;
            let keys = optional_keys(node_object, frames, path, &["x", "y", "radius"])?;
            Ok(Node::Circle(CircleNode {
                id,
                x,
                y,
                radius,
                fill,
                keys,
            }))
        }
        "image" => {
            reject_unknown_fields(
                node_object,
                &["id", "kind", "x", "y", "width", "height", "source", "keys"],
                path,
            )?;
            let id = parse_node_id(node_object, path, seen)?;
            let x = f64_at(node_object, "x", path)?;
            let y = f64_at(node_object, "y", path)?;
            let width = non_negative(
                f64_at(node_object, "width", path)?,
                &format!("{path}.width"),
                "width",
            )?;
            let height = non_negative(
                f64_at(node_object, "height", path)?,
                &format!("{path}.height"),
                "height",
            )?;
            let source = string_at(node_object, "source", path)?;
            validate_asset_path(&source, &format!("{path}.source"))?;
            let keys = optional_keys(node_object, frames, path, &["x", "y", "width", "height"])?;
            Ok(Node::Image(ImageNode {
                id,
                x,
                y,
                width,
                height,
                source,
                keys,
            }))
        }
        "text" => {
            reject_unknown_fields(
                node_object,
                &[
                    "id", "kind", "x", "y", "text", "fill", "size", "width", "align", "keys",
                ],
                path,
            )?;
            let id = parse_node_id(node_object, path, seen)?;
            let x = f64_at(node_object, "x", path)?;
            let y = f64_at(node_object, "y", path)?;
            let text = string_at(node_object, "text", path)?;
            let fill = string_at(node_object, "fill", path)?;
            validate_color(&fill, &format!("{path}.fill"))?;
            let size = positive(
                optional_f64_at(node_object, "size", path)?.unwrap_or(1.0),
                &format!("{path}.size"),
                "size",
            )?;
            let width = match optional_f64_at(node_object, "width", path)? {
                Some(width) => Some(non_negative(width, &format!("{path}.width"), "width")?),
                None => None,
            };
            let align = parse_text_align(
                optional_string_at(node_object, "align", path)?,
                &format!("{path}.align"),
            )?;
            let keys = optional_keys(node_object, frames, path, &["x", "y", "width", "size"])?;
            Ok(Node::Text(TextNode {
                id,
                x,
                y,
                text,
                fill,
                size,
                width,
                align,
                keys,
            }))
        }
        "group" => {
            if group_depth >= MAX_GROUP_DEPTH {
                return Err(format!(
                    "{path}.kind: group nesting exceeds maximum depth {MAX_GROUP_DEPTH}"
                ));
            }
            reject_unknown_fields(
                node_object,
                &[
                    "id",
                    "kind",
                    "x",
                    "y",
                    "width",
                    "height",
                    "opacity",
                    "blend",
                    "offset",
                    "repeat",
                    "transform",
                    "children",
                    "keys",
                ],
                path,
            )?;
            let id = parse_node_id(node_object, path, seen)?;
            let x = f64_at(node_object, "x", path)?;
            let y = f64_at(node_object, "y", path)?;
            let width = non_negative(
                f64_at(node_object, "width", path)?,
                &format!("{path}.width"),
                "width",
            )?;
            let height = non_negative(
                f64_at(node_object, "height", path)?,
                &format!("{path}.height"),
                "height",
            )?;
            let opacity = optional_f64_at(node_object, "opacity", path)?.unwrap_or(1.0);
            if !(0.0..=1.0).contains(&opacity) {
                return Err(format!("{path}.opacity: opacity must be in 0..=1"));
            }
            let blend = parse_group_blend(
                optional_string_at(node_object, "blend", path)?,
                &format!("{path}.blend"),
            )?;
            let offset = optional_i64_at(node_object, "offset", path)?.unwrap_or(0);
            let repeat = match node_object.get("repeat") {
                Some(value) => Some(parse_repeat(value, frames, &format!("{path}.repeat"))?),
                None => None,
            };
            let transform = match node_object.get("transform") {
                Some(value) => Some(parse_transform(value, &format!("{path}.transform"))?),
                None => None,
            };
            let children_value = required(node_object, "children", path)?;
            let children_path = format!("{path}.children");
            let child_values = children_value
                .as_array()
                .ok_or_else(|| format!("{children_path}: expected an array"))?;
            let mut children = Vec::with_capacity(child_values.len());
            for (index, child) in child_values.iter().enumerate() {
                children.push(parse_node(
                    child,
                    &format!("{children_path}[{index}]"),
                    frames,
                    seen,
                    group_depth + 1,
                )?);
            }
            let keys = optional_keys(
                node_object,
                frames,
                path,
                &["x", "y", "width", "height", "opacity"],
            )?;
            Ok(Node::Group(GroupNode {
                id,
                x,
                y,
                width,
                height,
                opacity,
                blend,
                offset,
                repeat,
                transform,
                children,
                keys,
            }))
        }
        _ => Err(format!(
            "{path}.kind: unknown node kind {kind:?}; expected rect, circle, image, text or group"
        )),
    }
}

fn parse_nodes(nodes_value: &JsonValue, frames: u32) -> Result<Vec<Node>, String> {
    let node_values = nodes_value
        .as_array()
        .ok_or_else(|| "nodes: expected an array".to_string())?;
    let mut seen = HashSet::new();
    let mut nodes = Vec::with_capacity(node_values.len());
    for (index, node_value) in node_values.iter().enumerate() {
        nodes.push(parse_node(
            node_value,
            &format!("nodes[{index}]"),
            frames,
            &mut seen,
            0,
        )?);
    }
    Ok(nodes)
}

/// Parse and validate a v1 scene JSON document.
///
/// Validation rejects positional arrays, unknown fields, unsupported versions,
/// zero or oversized scene dimensions, zero frame counts, fps outside
/// `1..=240`, malformed hex colors, unknown node kinds with their field path,
/// duplicate IDs across nested groups, negative sizes or radii, invalid text
/// alignment, non-relative or escaping image paths, out-of-range group opacity,
/// malformed group repeat ranges or affine transforms, group nesting beyond
/// [`MAX_GROUP_DEPTH`], non-finite numeric values, unsupported animated
/// properties, empty or unordered keyframe tracks, and keyframes outside the
/// scene frame range. Colors are retained as strings after validating the
/// `#RRGGBB` or `#RRGGBBAA` representation.
pub fn parse(input: &str) -> Result<Scene, String> {
    let value = parse_json(input).map_err(|err| format!("scene json: {err}"))?;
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
    if width > MAX_AXIS {
        return Err(format!(
            "width: scene width {width} exceeds maximum {MAX_AXIS}"
        ));
    }
    if height > MAX_AXIS {
        return Err(format!(
            "height: scene height {height} exceeds maximum {MAX_AXIS}"
        ));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS {
        return Err(format!(
            "width,height: scene pixels {pixels} exceeds maximum {MAX_PIXELS}"
        ));
    }
    validate_color(&background, "background")?;
    if !(1..=240).contains(&fps) {
        return Err(format!("fps: expected 1..=240, got {fps}"));
    }
    if frames == 0 {
        return Err("frames: scene frame count must be greater than zero".to_string());
    }

    let nodes = parse_nodes(required(root, "nodes", "")?, frames)?;
    Ok(Scene {
        width,
        height,
        fps,
        frames,
        background,
        nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_schema_is_a_json_object() {
        let schema = parse_json(SCENE_V1_SCHEMA_JSON).expect("published schema must be valid JSON");
        assert!(schema.as_object().is_some());
    }
}
