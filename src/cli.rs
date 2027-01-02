//! Command-line argument parsing for the planned FLASH commands.
//!
//! The parser is pure and does not touch the file system or start subprocesses.
//! It expects arguments after the executable name. Parsing failures are invalid
//! invocation errors and correspond to process exit status 2 when the binary
//! wires this module in.

use crate::{bootstrap, encode, image::ImageAssetCache, inspect, raster, scene};
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

/// Process exit status reserved for invalid command-line arguments or scenes.
pub const INVALID_ARGUMENTS_EXIT_CODE: u8 = 2;

/// Complete command-line help for the planned command surface.
pub const HELP_TEXT: &str = "flash — CPU motion graphics renderer\n\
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

/// A successfully parsed invocation, or a request to print help.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParsedInvocation {
    /// Print [`HELP_TEXT`].
    Help,
    /// Run one FLASH command.
    Command(Command),
}

/// One supported FLASH command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    /// Render a complete scene.
    Render(RenderArgs),
    /// Render one zero-based frame.
    Frame(FrameArgs),
    /// Inspect a scene without rendering it.
    Inspect(InspectArgs),
}

/// Arguments for `flash render SCENE -o FILE`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderArgs {
    /// Scene JSON path.
    pub scene: PathBuf,
    /// Optional output video path.
    pub output: Option<PathBuf>,
    /// Optional final PNG sequence directory.
    pub png_sequence: Option<PathBuf>,
    /// Optional explicit project asset root.
    pub asset_root: Option<PathBuf>,
}

/// Arguments for `flash frame SCENE --at INDEX -o FILE`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameArgs {
    /// Scene JSON path.
    pub scene: PathBuf,
    /// Zero-based frame index.
    pub at: u32,
    /// Output image path.
    pub output: PathBuf,
    /// Optional explicit project asset root.
    pub asset_root: Option<PathBuf>,
}

/// Arguments for `flash inspect SCENE [--json]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectArgs {
    /// Scene JSON path.
    pub scene: PathBuf,
    /// Whether machine-readable JSON output was requested.
    pub json: bool,
    /// Optional explicit project asset root.
    pub asset_root: Option<PathBuf>,
}

/// An invalid command-line invocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    message: String,
}

impl ParseError {
    fn new(message: impl Into<String>) -> ParseError {
        ParseError {
            message: message.into(),
        }
    }

    /// Stable human-readable diagnostic, without a trailing newline.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for ParseError {}

/// Parse arguments after the executable name.
///
/// The parser accepts `-o` and `--output` interchangeably for `render` and
/// `frame`. Frame indices are decimal `u32` values, so negative, fractional,
/// empty, and overflowing indices are rejected before any work starts. Help is
/// recognized only in option positions; after `--`, a help-like token remains
/// a literal positional path.
pub fn parse<I, S>(args: I) -> Result<ParsedInvocation, ParseError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(ParsedInvocation::Help);
    }
    if args[0] == "help" {
        if args.len() == 1 {
            return Ok(ParsedInvocation::Help);
        }
        return Err(ParseError::new(format!(
            "error: unexpected argument '{}' for help",
            args[1]
        )));
    }

    let command = args[0].as_str();
    let rest = &args[1..];
    match command {
        "render" => Ok(match parse_render(rest)? {
            Some(command) => ParsedInvocation::Command(Command::Render(command)),
            None => ParsedInvocation::Help,
        }),
        "frame" => Ok(match parse_frame(rest)? {
            Some(command) => ParsedInvocation::Command(Command::Frame(command)),
            None => ParsedInvocation::Help,
        }),
        "inspect" => Ok(match parse_inspect(rest)? {
            Some(command) => ParsedInvocation::Command(Command::Inspect(command)),
            None => ParsedInvocation::Help,
        }),
        _ if command.starts_with('-') => {
            Err(ParseError::new(format!("error: unknown flag '{command}'")))
        }
        _ => Err(ParseError::new(format!(
            "error: unknown command '{command}'"
        ))),
    }
}

fn parse_render(args: &[String]) -> Result<Option<RenderArgs>, ParseError> {
    let Some(parsed) = parse_render_like(args, "render", false)? else {
        return Ok(None);
    };
    if parsed.output.is_none() && parsed.png_sequence.is_none() {
        return Err(ParseError::new(
            "error: render command requires -o <file> or --png-sequence <dir>",
        ));
    }
    Ok(Some(RenderArgs {
        scene: parsed.scene,
        output: parsed.output,
        png_sequence: parsed.png_sequence,
        asset_root: parsed.asset_root,
    }))
}

fn parse_frame(args: &[String]) -> Result<Option<FrameArgs>, ParseError> {
    let Some(parsed) = parse_render_like(args, "frame", true)? else {
        return Ok(None);
    };
    Ok(Some(FrameArgs {
        scene: parsed.scene,
        at: parsed
            .at
            .ok_or_else(|| ParseError::new("error: frame command requires --at <index>"))?,
        output: parsed
            .output
            .ok_or_else(|| ParseError::new("error: frame command requires -o <file>"))?,
        asset_root: parsed.asset_root,
    }))
}

struct RenderLike {
    scene: PathBuf,
    at: Option<u32>,
    output: Option<PathBuf>,
    png_sequence: Option<PathBuf>,
    asset_root: Option<PathBuf>,
}

fn parse_render_like(
    args: &[String],
    command: &str,
    frame_index_allowed: bool,
) -> Result<Option<RenderLike>, ParseError> {
    let mut scene: Option<PathBuf> = None;
    let mut at: Option<u32> = None;
    let mut output: Option<PathBuf> = None;
    let mut png_sequence: Option<PathBuf> = None;
    let mut asset_root: Option<PathBuf> = None;
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();
        if !positional_only && (argument == "-h" || argument == "--help") {
            return Ok(None);
        } else if !positional_only && argument == "--" {
            positional_only = true;
        } else if !positional_only && argument == "--at" {
            if at.is_some() {
                return Err(ParseError::new("error: --at provided more than once"));
            }
            if !frame_index_allowed {
                return Err(unknown_flag(command, argument));
            }
            index += 1;
            let value = args
                .get(index)
                .ok_or_else(|| ParseError::new("error: --at requires a frame index"))?;
            at = Some(parse_frame_index(value)?);
        } else if !positional_only && argument.starts_with("--at=") {
            if at.is_some() {
                return Err(ParseError::new("error: --at provided more than once"));
            }
            if !frame_index_allowed {
                return Err(unknown_flag(command, "--at"));
            }
            at = Some(parse_frame_index(&argument[5..])?);
        } else if !positional_only && (argument == "-o" || argument == "--output") {
            if output.is_some() {
                return Err(ParseError::new(
                    "error: output option provided more than once",
                ));
            }
            index += 1;
            let value = args
                .get(index)
                .ok_or_else(|| ParseError::new("error: -o/--output requires an output file"))?;
            if value == "--" || value.starts_with('-') {
                return Err(ParseError::new(
                    "error: -o/--output requires an output file",
                ));
            }
            output = Some(parse_output_path(value, command)?);
        } else if !positional_only && argument.starts_with("--output=") {
            if output.is_some() {
                return Err(ParseError::new(
                    "error: output option provided more than once",
                ));
            }
            output = Some(parse_output_path(&argument[9..], command)?);
        } else if !positional_only && argument == "--png-sequence" {
            if command != "render" {
                return Err(unknown_flag(command, argument));
            }
            if png_sequence.is_some() {
                return Err(ParseError::new(
                    "error: --png-sequence provided more than once",
                ));
            }
            index += 1;
            let value = args.get(index).ok_or_else(|| {
                ParseError::new("error: --png-sequence requires an output directory")
            })?;
            if value == "--" || value.starts_with('-') {
                return Err(ParseError::new(
                    "error: --png-sequence requires an output directory",
                ));
            }
            png_sequence = Some(parse_output_path(value, command)?);
        } else if !positional_only && argument.starts_with("--png-sequence=") {
            if command != "render" {
                return Err(unknown_flag(command, "--png-sequence"));
            }
            if png_sequence.is_some() {
                return Err(ParseError::new(
                    "error: --png-sequence provided more than once",
                ));
            }
            png_sequence = Some(parse_output_path(&argument[15..], command)?);
        } else if !positional_only && argument == "--asset-root" {
            if asset_root.is_some() {
                return Err(ParseError::new(
                    "error: --asset-root provided more than once",
                ));
            }
            index += 1;
            let value = args
                .get(index)
                .ok_or_else(|| ParseError::new("error: --asset-root requires a directory"))?;
            if value == "--" || value.starts_with('-') {
                return Err(ParseError::new("error: --asset-root requires a directory"));
            }
            asset_root = Some(parse_output_path(value, command)?);
        } else if !positional_only && argument.starts_with("--asset-root=") {
            if asset_root.is_some() {
                return Err(ParseError::new(
                    "error: --asset-root provided more than once",
                ));
            }
            asset_root = Some(parse_output_path(&argument[13..], command)?);
        } else if !positional_only && argument.starts_with('-') {
            return Err(unknown_flag(command, argument));
        } else if scene.is_none() {
            scene = Some(parse_scene_path(argument, command)?);
        } else {
            return Err(ParseError::new(format!(
                "error: unexpected argument '{argument}' for {command} command"
            )));
        }
        index += 1;
    }

    let scene = scene
        .ok_or_else(|| ParseError::new(format!("error: {command} command requires <scene>")))?;
    Ok(Some(RenderLike {
        scene,
        at,
        output,
        png_sequence,
        asset_root,
    }))
}

fn parse_inspect(args: &[String]) -> Result<Option<InspectArgs>, ParseError> {
    let mut scene: Option<PathBuf> = None;
    let mut json = false;
    let mut asset_root: Option<PathBuf> = None;
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();
        if !positional_only && (argument == "-h" || argument == "--help") {
            return Ok(None);
        } else if !positional_only && argument == "--" {
            positional_only = true;
        } else if !positional_only && argument == "--json" {
            if json {
                return Err(ParseError::new("error: --json provided more than once"));
            }
            json = true;
        } else if !positional_only && argument == "--asset-root" {
            if asset_root.is_some() {
                return Err(ParseError::new(
                    "error: --asset-root provided more than once",
                ));
            }
            index += 1;
            let value = args
                .get(index)
                .ok_or_else(|| ParseError::new("error: --asset-root requires a directory"))?;
            if value == "--" || value.starts_with('-') {
                return Err(ParseError::new("error: --asset-root requires a directory"));
            }
            asset_root = Some(parse_output_path(value, "inspect")?);
        } else if !positional_only && argument.starts_with("--asset-root=") {
            if asset_root.is_some() {
                return Err(ParseError::new(
                    "error: --asset-root provided more than once",
                ));
            }
            asset_root = Some(parse_output_path(&argument[13..], "inspect")?);
        } else if !positional_only && argument.starts_with('-') {
            return Err(unknown_flag("inspect", argument));
        } else if scene.is_none() {
            scene = Some(parse_scene_path(argument, "inspect")?);
        } else {
            return Err(ParseError::new(format!(
                "error: unexpected argument '{argument}' for inspect command"
            )));
        }
        index += 1;
    }

    Ok(Some(InspectArgs {
        scene: scene.ok_or_else(|| ParseError::new("error: inspect command requires <scene>"))?,
        json,
        asset_root,
    }))
}

fn parse_scene_path(value: &str, command: &str) -> Result<PathBuf, ParseError> {
    if value.is_empty() {
        return Err(ParseError::new(format!(
            "error: {command} command requires a non-empty scene path"
        )));
    }
    Ok(PathBuf::from(value))
}

fn parse_output_path(value: &str, command: &str) -> Result<PathBuf, ParseError> {
    if value.is_empty() {
        return Err(ParseError::new(format!(
            "error: {command} command requires a non-empty output file"
        )));
    }
    Ok(PathBuf::from(value))
}

fn parse_frame_index(value: &str) -> Result<u32, ParseError> {
    value.parse::<u32>().map_err(|_| {
        ParseError::new(format!(
            "error: invalid frame index '{value}': expected an unsigned integer from 0 to {}",
            u32::MAX
        ))
    })
}

fn unknown_flag(command: &str, flag: &str) -> ParseError {
    ParseError::new(format!(
        "error: unknown flag '{flag}' for {command} command"
    ))
}

enum RunFailure {
    Invalid(String),
    Runtime(String),
    SilentInvalid,
}

impl RunFailure {
    fn exit_code(&self) -> ExitCode {
        match self {
            RunFailure::Invalid(_) | RunFailure::SilentInvalid => {
                ExitCode::from(INVALID_ARGUMENTS_EXIT_CODE)
            }
            RunFailure::Runtime(_) => ExitCode::FAILURE,
        }
    }

    fn message(&self) -> Option<&str> {
        match self {
            RunFailure::Invalid(message) | RunFailure::Runtime(message) => Some(message),
            RunFailure::SilentInvalid => None,
        }
    }
}

fn invalid(message: impl Into<String>) -> RunFailure {
    RunFailure::Invalid(message.into())
}

fn runtime(message: impl Into<String>) -> RunFailure {
    RunFailure::Runtime(message.into())
}

/// Run the FLASH command line using arguments after the executable name.
///
/// Exit status follows the cross-lane CLI contract: 0 for success, 2 for
/// invalid arguments or scenes, and 1 for runtime failures. The legacy
/// `bootstrap` command remains available for the fixed raw-frame smoke output.
pub fn run<I, S>(args: I) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    if args.first().map(String::as_str) == Some("bootstrap") {
        return match bootstrap::render(&mut io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: output failed: {error}");
                ExitCode::FAILURE
            }
        };
    }

    let invocation = match parse(args) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("{}", error.message());
            return ExitCode::from(INVALID_ARGUMENTS_EXIT_CODE);
        }
    };
    match invocation {
        ParsedInvocation::Help => {
            print!("{HELP_TEXT}");
            ExitCode::SUCCESS
        }
        ParsedInvocation::Command(command) => match run_command(command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                if let Some(message) = error.message() {
                    eprintln!("{message}");
                }
                error.exit_code()
            }
        },
    }
}

fn run_command(command: Command) -> Result<(), RunFailure> {
    match command {
        Command::Frame(args) => run_frame(args),
        Command::Render(args) => run_render(args),
        Command::Inspect(args) => run_inspect(args),
    }
}

fn read_scene(path: &Path) -> Result<String, RunFailure> {
    fs::read_to_string(path).map_err(|error| {
        invalid(format!(
            "error: failed to read scene {}: {error}",
            path.display()
        ))
    })
}

fn parse_scene_input(input: &str) -> Result<scene::Scene, RunFailure> {
    scene::parse(input).map_err(|error| invalid(format!("error: invalid scene: {error}")))
}

fn asset_cache(
    scene_path: &Path,
    explicit: Option<&PathBuf>,
) -> Result<ImageAssetCache, RunFailure> {
    let default_root;
    let root = match explicit {
        Some(root) => root.as_path(),
        None => {
            default_root = scene_path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            default_root.as_path()
        }
    };
    ImageAssetCache::new(root).map_err(|error| {
        invalid(format!(
            "error: invalid asset root {}: {error}",
            root.display()
        ))
    })
}

fn render_document_frame(
    document: &scene::Scene,
    index: u32,
    assets: &mut ImageAssetCache,
) -> Result<crate::canvas::Frame, RunFailure> {
    raster::render_frame_with_assets(document, index, assets)
        .map_err(|error| runtime(format!("error: failed to render frame {index}: {error}")))
}

fn run_frame(args: FrameArgs) -> Result<(), RunFailure> {
    let input = read_scene(&args.scene)?;
    let document = parse_scene_input(&input)?;
    if args.at >= document.frames {
        return Err(invalid(format!(
            "error: frame index {} is outside the {}-frame scene",
            args.at, document.frames
        )));
    }
    encode::validate_png_path(&args.output).map_err(|error| invalid(format!("error: {error}")))?;
    let mut assets = asset_cache(&args.scene, args.asset_root.as_ref())?;
    let frame = render_document_frame(&document, args.at, &mut assets)?;
    write_png_frame(&frame, &args.output).map_err(|error| {
        runtime(format!(
            "error: failed to write png {}: {error}",
            args.output.display()
        ))
    })
}

fn run_render(args: RenderArgs) -> Result<(), RunFailure> {
    let remove_video_on_error = args
        .output
        .as_ref()
        .is_some_and(|output| fs::symlink_metadata(output).is_err());
    let video_output = args.output.clone();
    match run_render_inner(args) {
        Ok(()) => Ok(()),
        Err(error) => {
            if remove_video_on_error {
                if let Some(output) = video_output {
                    let _ = fs::remove_file(output);
                }
            }
            Err(error)
        }
    }
}

fn run_render_inner(args: RenderArgs) -> Result<(), RunFailure> {
    let input = read_scene(&args.scene)?;
    let document = parse_scene_input(&input)?;
    if let Some(output) = args.output.as_ref() {
        validate_mp4_output_path(output)?;
    }
    let export = args
        .output
        .as_ref()
        .map(|output| {
            encode::RawVideoExport::new(document.width, document.height, document.fps, output)
                .map_err(|error| invalid(format!("error: {error}")))
        })
        .transpose()?;
    let mut sequence = args
        .png_sequence
        .as_ref()
        .map(|path| png_sequence_export(&document, path, args.output.as_ref()))
        .transpose()?;
    let asset_root = asset_cache(&args.scene, args.asset_root.as_ref())?
        .root()
        .to_path_buf();
    let mut encoder = export
        .map(encode::FFmpegEncoder::spawn)
        .transpose()
        .map_err(|error| runtime(format!("error: failed to start ffmpeg: {error}")))?;
    for index in 0..document.frames {
        let mut assets = ImageAssetCache::new(&asset_root).map_err(|error| {
            runtime(format!(
                "error: invalid asset root {}: {error}",
                asset_root.display()
            ))
        })?;
        let frame = render_document_frame(&document, index, &mut assets)?;
        if let Some(encoder) = encoder.as_mut() {
            encoder.write_frame(frame.bytes()).map_err(|error| {
                runtime(format!("error: failed to stream frame {index}: {error}"))
            })?;
        }
        if let Some(sequence) = sequence.as_mut() {
            sequence.write_frame(frame.bytes()).map_err(|error| {
                runtime(format!(
                    "error: failed to write png sequence frame {index}: {error}"
                ))
            })?;
        }
    }
    if let Some(encoder) = encoder {
        encoder
            .finish()
            .map_err(|error| runtime(format!("error: ffmpeg export failed: {error}")))?;
    }
    if let Some(output) = args.output.as_ref() {
        encode::verify_playable_video(
            output,
            document.width,
            document.height,
            document.fps,
            document.frames,
        )
        .map_err(|error| {
            runtime(format!(
                "error: exported video {} is not playable as expected: {error}",
                output.display()
            ))
        })?;
    }
    if let Some(sequence) = sequence {
        sequence
            .finish()
            .map_err(|error| runtime(format!("error: png sequence export failed: {error}")))?;
    }
    Ok(())
}

fn canonical_output_key(path: &Path) -> Option<PathBuf> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name()?;
    Some(parent.canonicalize().ok()?.join(name))
}

fn png_sequence_export(
    document: &scene::Scene,
    path: &Path,
    video_output: Option<&PathBuf>,
) -> Result<encode::PngSequenceExport, RunFailure> {
    let name = path.file_name().ok_or_else(|| {
        invalid(format!(
            "error: png sequence output {} must include a directory name",
            path.display()
        ))
    })?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let final_path = parent.join(name);
    if fs::symlink_metadata(&final_path).is_ok() {
        return Err(invalid(format!(
            "error: png sequence output {} already exists; refusing to overwrite",
            final_path.display()
        )));
    }
    if let Some(video_output) = video_output {
        let same_lexical_path =
            video_output.as_path() == path || video_output.as_path() == final_path;
        let same_canonical_parent = canonical_output_key(video_output)
            .is_some_and(|video_key| Some(video_key) == canonical_output_key(&final_path));
        if same_lexical_path || same_canonical_parent {
            return Err(invalid(
                "error: png sequence output must be different from the video output",
            ));
        }
    }
    encode::PngSequenceExport::new(
        document.width,
        document.height,
        parent,
        name.to_string_lossy(),
    )
    .map_err(|error| invalid(format!("error: {error}")))
}

fn run_inspect(args: InspectArgs) -> Result<(), RunFailure> {
    let input = read_scene(&args.scene)?;
    let root = match args.asset_root.as_ref() {
        Some(root) => root.clone(),
        None => args
            .scene
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf(),
    };
    let inspection = inspect::inspect_scene_in_project(&input, &root).map_err(|error| {
        invalid(format!(
            "error: invalid asset root {}: {error}",
            root.display()
        ))
    })?;
    if args.json {
        println!("{}", inspection.to_json());
    }
    let blocking = inspection
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.severity().blocks_output());
    if !args.json && inspection.valid() && blocking.is_none() {
        println!(
            "scene valid: predicted_frames={}",
            inspection.predicted_frames().unwrap_or(0)
        );
    }
    if inspection.valid() && blocking.is_none() {
        Ok(())
    } else if args.json {
        Err(RunFailure::SilentInvalid)
    } else {
        let diagnostic = blocking
            .or_else(|| inspection.diagnostics().first())
            .expect("invalid inspections always carry one diagnostic");
        Err(invalid(format!(
            "error: {}: {}",
            diagnostic.code(),
            diagnostic.hint()
        )))
    }
}

fn validate_mp4_output_path(path: &Path) -> Result<(), RunFailure> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    if extension.as_deref() == Some("mp4") {
        Ok(())
    } else {
        Err(invalid(
            "error: render output path must use the .mp4 extension",
        ))
    }
}

static PNG_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_png_frame(frame: &crate::canvas::Frame, output: &Path) -> Result<(), String> {
    match fs::symlink_metadata(output) {
        Ok(_) => {
            return Err(
                "output already exists; remove it before exporting a replacement".to_string(),
            );
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(format!("output metadata failed: {error}")),
    }
    for _ in 0..100 {
        let sequence = PNG_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let staged = staged_png_path(output, sequence)?;
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
        {
            Ok(file) => {
                let result = write_png_encoded(frame, file).and_then(|()| {
                    fs::hard_link(&staged, output)
                        .map_err(|error| format!("publish link failed: {error}"))
                });
                let _ = fs::remove_file(&staged);
                return result;
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("staged create failed: {error}")),
        }
    }
    Err("staged create failed: too many temporary path collisions".to_string())
}

fn staged_png_path(output: &Path, sequence: u64) -> Result<PathBuf, String> {
    let file_name = output
        .file_name()
        .ok_or_else(|| "png output path must include a file name".to_string())?;
    let mut staged = OsString::from(".");
    staged.push(file_name);
    staged.push(format!(".tmp-{}-{sequence}", process::id()));
    Ok(output.with_file_name(staged))
}

fn write_png_encoded(frame: &crate::canvas::Frame, file: fs::File) -> Result<(), String> {
    let mut encoder = png::Encoder::new(file, frame.width(), frame.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("header write failed: {error}"))?;
    writer
        .write_image_data(frame.bytes())
        .map_err(|error| format!("image data write failed: {error}"))?;
    writer
        .finish()
        .map_err(|error| format!("finish failed: {error}"))?;
    Ok(())
}
