# Scene v1 compatibility

Scene v1 is the keyed JSON document described structurally by `v1.schema.json` in this directory and validated semantically by `flash_render::scene::parse`. The schema is a compatibility contract for field names, node kinds and value shapes; it is not a replacement for the Rust parser.

## Versioning and extension rules

- `version` must be exactly integer `1`. Any other version is unsupported rather than interpreted partially.
- Documents and nodes are objects, never positional arrays. Unknown fields are rejected so a newer producer cannot silently change meaning for an older reader.
- Node kinds are `rect`, `circle`, `image`, `text` and `group`. Unknown kinds are rejected at their node `.kind` path.
- Node ids must be non-empty and unique across the whole document, including nested groups.
- Colors are `#RRGGBB` or `#RRGGBBAA`. The parser preserves the original string after validation.
- Image sources are portable project-relative paths. Absolute, escaping, URL, drive-qualified, backslash, empty-component and control-character paths are invalid.
- Group nesting is limited to eight group levels. Generic JSON nesting is limited to 64 enclosing value levels.

## Numeric compatibility

Scene numbers are finite binary64 values after JSON decoding. Integer fields such as dimensions, frame numbers, version and group offsets must use exact decimal integer lexical forms; fractions and exponent notation are rejected even when their mathematical value is integral. Frame indexes are zero-based and must remain inside the scene timeline. Keyframe tracks must be non-empty and strictly increasing. Size-like animated values follow the same sign rules as their base fields.

## Diagnostics and malformed input

Malformed input is part of the compatibility surface. For valid UTF-8 input strings, `parse` must return `Err` rather than panic for malformed JSON, unsupported document shapes or invalid scene semantics. Errors begin with the most specific stable field path available, such as `background`, `nodes[0].fill` or `nodes[0].keys.width[0][1]`; malformed JSON uses the `scene json:` prefix with a character position.

The executable fixtures in `fixtures/scene/v1/` lock representative positive compatibility and exact negative diagnostics. The deterministic mutation corpus in `tests/scene_mutation.rs` replays bounded structural mutations of those fixtures and the two JSON nesting boundaries. It exists to catch panic, decoding and determinism regressions; it is not a fuzzer and does not weaken the requirement that all errors carry useful field context.
