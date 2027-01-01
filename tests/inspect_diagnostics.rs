use flash_render::inspect::{codes, diagnostics_to_json, Diagnostic, Severity, SCHEMA_VERSION};

#[test]
fn snapshot_versioned_report_with_stable_locators_and_hints() {
    let invalid = Diagnostic::error(
        codes::INVALID_FIELD,
        Some("hero"),
        "$.nodes[0].width",
        Some(0),
        "Set width to a positive integer within the scene bounds",
    )
    .unwrap();
    let clipped = Diagnostic::warning(
        codes::CLIPPED_CONTENT,
        Some("caption"),
        "$.nodes[2].text",
        Some(u32::MAX),
        "Move the node inside the canvas or enlarge its clip",
    )
    .unwrap();
    let missing = Diagnostic::info(
        codes::MISSING_ASSET,
        None,
        "$.nodes[1].source",
        None,
        "Create the asset at the referenced project-relative path",
    )
    .unwrap();

    assert_eq!(
        diagnostics_to_json(&[invalid, clipped, missing]),
        r#"{"version":1,"diagnostics":[{"code":"invalid-field","severity":"error","node":"hero","path":"$.nodes[0].width","frame":0,"hint":"Set width to a positive integer within the scene bounds"},{"code":"clipped-content","severity":"warning","node":"caption","path":"$.nodes[2].text","frame":4294967295,"hint":"Move the node inside the canvas or enlarge its clip"},{"code":"missing-asset","severity":"info","node":null,"path":"$.nodes[1].source","frame":null,"hint":"Create the asset at the referenced project-relative path"}]}"#
    );
}

#[test]
fn schema_version_and_initial_codes_are_stable_and_valid() {
    assert_eq!(SCHEMA_VERSION, 1);
    for code in [
        codes::INVALID_SCENE,
        codes::INVALID_FIELD,
        codes::MISSING_ASSET,
        codes::UNSUPPORTED_GLYPH,
        codes::CLIPPED_CONTENT,
        codes::RESOURCE_LIMIT,
    ] {
        Diagnostic::info(code, None, "$", None, "stable code fixture").unwrap();
    }
}

#[test]
fn severity_spellings_and_output_rules_are_stable() {
    assert_eq!(Severity::Info.as_str(), "info");
    assert_eq!(Severity::Warning.as_str(), "warning");
    assert_eq!(Severity::Error.as_str(), "error");
    assert!(!Severity::Info.blocks_output());
    assert!(!Severity::Warning.blocks_output());
    assert!(Severity::Error.blocks_output());
}

#[test]
fn json_escapes_control_characters_without_changing_unicode_text() {
    let diagnostic = Diagnostic::warning(
        codes::UNSUPPORTED_GLYPH,
        Some("caption"),
        "$.nodes[0].text",
        Some(7),
        "Replace unsupported glyph \"☀\" in line one\nbefore export\u{1}",
    )
    .unwrap();
    let json = diagnostic.to_json();
    assert!(
        json.contains("glyph \\\"☀\\\""),
        "quotes around glyph must be escaped: {json}"
    );
    assert!(json.contains(r#"\n"#), "newline must be escaped: {json}");
    assert!(
        json.contains(r#"\u0001"#),
        "control byte must be escaped: {json}"
    );
    assert!(
        !json.chars().any(|ch| ch < '\u{20}'),
        "JSON must not contain raw control characters: {json}"
    );
    assert!(
        json.contains("☀"),
        "unicode text must remain readable: {json}"
    );
}

#[test]
fn rejects_invalid_codes_paths_hints_and_nodes_without_panicking() {
    for code in ["", "Invalid", "-bad", "bad-", "bad--code", "bad_code"] {
        assert!(
            Diagnostic::info(code, None, "$", None, "hint").is_err(),
            "code {code:?} must fail"
        );
    }
    assert!(Diagnostic::info(codes::INVALID_FIELD, None, "nodes[0]", None, "hint").is_err());
    assert!(Diagnostic::info(codes::INVALID_FIELD, None, "$", None, "").is_err());
    assert!(Diagnostic::info(codes::INVALID_FIELD, Some(""), "$", None, "hint").is_err());
}
