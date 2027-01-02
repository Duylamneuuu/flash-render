use flash_render::cli::{parse, Command, FrameArgs, InspectArgs, ParsedInvocation, RenderArgs};
use std::path::PathBuf;

const EXPECTED_HELP: &str = "flash — CPU motion graphics renderer\n\
\n\
Usage:\n\
  flash render <scene> [-o <file.mp4>] [--png-sequence <dir>] [--asset-root <dir>]\n\
  flash frame <scene> --at <index> -o <file> [--asset-root <dir>]\n\
  flash inspect <scene> [--json] [--asset-root <dir>]\n\
\n\
Options:\n\
  -o, --output <file>  Output file for render video or frame image.\n\
      --at <index>     Zero-based frame index for frame.\n\
      --json           Emit machine-readable inspect JSON.\n\
      --png-sequence <dir>  Export every rendered frame as a PNG sequence.\n\
      --asset-root <dir>    Root for project-relative image assets (default: scene directory).\n\
  -h, --help           Show this help.\n";

fn error(args: &[&str]) -> String {
    parse(args.iter().copied())
        .expect_err("arguments must be invalid")
        .message()
        .to_owned()
}

#[test]
fn help_text_is_golden_and_help_invocations_are_pure_parse_results() {
    assert_eq!(flash_render::cli::HELP_TEXT, EXPECTED_HELP);
    assert_eq!(parse(Vec::<&str>::new()).unwrap(), ParsedInvocation::Help);
    assert_eq!(parse(["--help"]).unwrap(), ParsedInvocation::Help);
    assert_eq!(parse(["frame", "--help"]).unwrap(), ParsedInvocation::Help);
    assert_eq!(parse(["help"]).unwrap(), ParsedInvocation::Help);
}

#[test]
fn parses_render_frame_and_inspect_target_commands() {
    assert_eq!(
        parse(["render", "scene with spaces.json", "-o", "out file.mp4"]).unwrap(),
        ParsedInvocation::Command(Command::Render(RenderArgs {
            scene: PathBuf::from("scene with spaces.json"),
            output: Some(PathBuf::from("out file.mp4")),
            png_sequence: None,
            asset_root: None,
        }))
    );
    assert_eq!(
        parse(["frame", "scene.json", "--at", "23", "--output", "frame.png"]).unwrap(),
        ParsedInvocation::Command(Command::Frame(FrameArgs {
            scene: PathBuf::from("scene.json"),
            at: 23,
            output: PathBuf::from("frame.png"),
            asset_root: None,
        }))
    );
    assert_eq!(
        parse(["inspect", "scene.json", "--json"]).unwrap(),
        ParsedInvocation::Command(Command::Inspect(InspectArgs {
            scene: PathBuf::from("scene.json"),
            json: true,
            asset_root: None,
        }))
    );
    assert_eq!(
        parse(["inspect", "scene.json"]).unwrap(),
        ParsedInvocation::Command(Command::Inspect(InspectArgs {
            scene: PathBuf::from("scene.json"),
            json: false,
            asset_root: None,
        }))
    );
}

#[test]
fn unknown_flags_have_stable_golden_diagnostics() {
    assert_eq!(
        error(&["render", "scene.json", "--wat", "-o", "out.mp4"]),
        "error: unknown flag '--wat' for render command"
    );
    assert_eq!(
        error(&[
            "frame",
            "scene.json",
            "--json",
            "--at",
            "0",
            "-o",
            "out.png"
        ]),
        "error: unknown flag '--json' for frame command"
    );
    assert_eq!(
        error(&["inspect", "scene.json", "-o", "out.txt"]),
        "error: unknown flag '-o' for inspect command"
    );
    assert_eq!(error(&["--version"]), "error: unknown flag '--version'");
}

#[test]
fn invalid_frame_indices_have_stable_golden_diagnostics() {
    let suffix = "expected an unsigned integer from 0 to 4294967295";
    for invalid in ["-1", "1.5", "abc", "", "4294967296"] {
        let diagnostic = error(&["frame", "scene.json", "--at", invalid, "-o", "frame.png"]);
        assert_eq!(
            diagnostic,
            format!("error: invalid frame index '{invalid}': {suffix}")
        );
    }
}

#[test]
fn frame_index_boundary_values_are_checked_before_work_starts() {
    assert_eq!(
        parse(["frame", "scene.json", "--at=4294967295", "-o", "frame.png"]).unwrap(),
        ParsedInvocation::Command(Command::Frame(FrameArgs {
            scene: PathBuf::from("scene.json"),
            at: u32::MAX,
            output: PathBuf::from("frame.png"),
            asset_root: None,
        }))
    );
    assert_eq!(
        error(&[
            "frame",
            "scene.json",
            "--at=4294967296",
            "-o",
            "frame.png"
        ]),
        "error: invalid frame index '4294967296': expected an unsigned integer from 0 to 4294967295"
    );
}

#[test]
fn missing_and_duplicate_required_options_are_rejected() {
    assert_eq!(
        error(&["frame", "scene.json", "-o", "frame.png"]),
        "error: frame command requires --at <index>"
    );
    assert_eq!(
        error(&["frame", "scene.json", "--at", "0"]),
        "error: frame command requires -o <file>"
    );
    assert_eq!(
        error(&["render", "scene.json"]),
        "error: render command requires -o <file> or --png-sequence <dir>"
    );
    assert_eq!(
        error(&[
            "frame",
            "scene.json",
            "--at",
            "0",
            "--at",
            "1",
            "-o",
            "frame.png"
        ]),
        "error: --at provided more than once"
    );
    assert_eq!(
        error(&["inspect", "scene.json", "--json", "--json"]),
        "error: --json provided more than once"
    );
}

#[test]
fn extra_or_missing_positionals_are_rejected_without_panics() {
    assert_eq!(error(&["render"]), "error: render command requires <scene>");
    assert_eq!(
        error(&["inspect", "one.json", "two.json"]),
        "error: unexpected argument 'two.json' for inspect command"
    );
    assert_eq!(error(&["wat"]), "error: unknown command 'wat'");
}

#[test]
fn help_like_paths_after_end_of_options_are_literal() {
    assert_eq!(
        parse(["inspect", "--", "--help"]).unwrap(),
        ParsedInvocation::Command(Command::Inspect(InspectArgs {
            scene: PathBuf::from("--help"),
            json: false,
            asset_root: None,
        }))
    );
    assert_eq!(
        parse(["render", "scene.json", "--output=--help"]).unwrap(),
        ParsedInvocation::Command(Command::Render(RenderArgs {
            scene: PathBuf::from("scene.json"),
            output: Some(PathBuf::from("--help")),
            png_sequence: None,
            asset_root: None,
        }))
    );
    assert_eq!(
        error(&["render", "scene.json", "-o", "--help"]),
        "error: -o/--output requires an output file"
    );
}

#[test]
fn separated_output_options_do_not_swallow_flags_or_end_markers() {
    for args in [
        &["render", "scene.json", "-o", "--json"][..],
        &["render", "scene.json", "--output", "--json"][..],
        &["frame", "scene.json", "--at", "0", "-o", "--at=1"][..],
        &["frame", "scene.json", "--at", "0", "-o", "--"][..],
    ] {
        assert_eq!(error(args), "error: -o/--output requires an output file");
    }
}

#[test]
fn empty_scene_and_output_paths_are_rejected() {
    assert_eq!(
        error(&["render", "", "-o", "out.mp4"]),
        "error: render command requires a non-empty scene path"
    );
    assert_eq!(
        error(&["frame", "", "--at", "0", "-o", "frame.png"]),
        "error: frame command requires a non-empty scene path"
    );
    assert_eq!(
        error(&["inspect", ""]),
        "error: inspect command requires a non-empty scene path"
    );
    assert_eq!(
        error(&["render", "scene.json", "-o", ""]),
        "error: render command requires a non-empty output file"
    );
    assert_eq!(
        error(&["frame", "scene.json", "--at", "0", "--output="]),
        "error: frame command requires a non-empty output file"
    );
}

#[test]
fn parses_png_sequence_and_asset_root_options() {
    assert_eq!(
        parse([
            "render",
            "scene.json",
            "-o",
            "out.mp4",
            "--png-sequence",
            "sequence output",
            "--asset-root",
            "project root"
        ])
        .unwrap(),
        ParsedInvocation::Command(Command::Render(RenderArgs {
            scene: PathBuf::from("scene.json"),
            output: Some(PathBuf::from("out.mp4")),
            png_sequence: Some(PathBuf::from("sequence output")),
            asset_root: Some(PathBuf::from("project root")),
        }))
    );
    assert_eq!(
        parse([
            "frame",
            "scene.json",
            "--at",
            "0",
            "-o",
            "frame.png",
            "--asset-root=project root"
        ])
        .unwrap(),
        ParsedInvocation::Command(Command::Frame(FrameArgs {
            scene: PathBuf::from("scene.json"),
            at: 0,
            output: PathBuf::from("frame.png"),
            asset_root: Some(PathBuf::from("project root")),
        }))
    );
    assert_eq!(
        parse([
            "inspect",
            "scene.json",
            "--json",
            "--asset-root=project root"
        ])
        .unwrap(),
        ParsedInvocation::Command(Command::Inspect(InspectArgs {
            scene: PathBuf::from("scene.json"),
            json: true,
            asset_root: Some(PathBuf::from("project root")),
        }))
    );
}

#[test]
fn sequence_and_asset_root_option_boundaries_are_rejected() {
    assert_eq!(
        error(&[
            "render",
            "scene.json",
            "-o",
            "out.mp4",
            "--png-sequence",
            "one",
            "--png-sequence=two"
        ]),
        "error: --png-sequence provided more than once"
    );
    assert_eq!(
        error(&[
            "render",
            "scene.json",
            "-o",
            "out.mp4",
            "--asset-root",
            "one",
            "--asset-root=two"
        ]),
        "error: --asset-root provided more than once"
    );
    assert_eq!(
        error(&["render", "scene.json", "-o", "out.mp4", "--png-sequence"]),
        "error: --png-sequence requires an output directory"
    );
    assert_eq!(
        error(&["inspect", "scene.json", "--asset-root"]),
        "error: --asset-root requires a directory"
    );
    assert_eq!(
        error(&[
            "frame",
            "scene.json",
            "--at",
            "0",
            "-o",
            "frame.png",
            "--png-sequence",
            "frames"
        ]),
        "error: unknown flag '--png-sequence' for frame command"
    );
}
