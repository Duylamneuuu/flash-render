//! Versioned machine-readable diagnostics.
//!
//! The inspect lane owns the stable JSON representation used by lint and CLI
//! output. Schema v1 is a compact JSON object with a top-level `version` and a
//! `diagnostics` array. Diagnostic object field order is part of the snapshot:
//! `code`, `severity`, `node`, `path`, `frame`, then `hint`. Unknown or absent
//! optional values are explicit JSON nulls rather than omitted fields.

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

/// Inspect a scene JSON document and report validity plus its predicted frame count.
///
/// This function never panics on malformed input and never executes scene-controlled
/// code. A valid scene has an empty diagnostics array. An invalid scene produces one
/// error diagnostic whose path is translated from scene validation format such as
/// `nodes[0].fill` to the stable JSONPath-like form `$.nodes[0].fill`.
pub fn inspect_scene(input: &str) -> SceneInspection {
    match crate::scene::parse(input) {
        Ok(scene) => SceneInspection {
            valid: true,
            predicted_frames: Some(scene.frames),
            diagnostics: Vec::new(),
        },
        Err(error) => SceneInspection {
            valid: false,
            predicted_frames: None,
            diagnostics: vec![scene_error_diagnostic(&error)],
        },
    }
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
