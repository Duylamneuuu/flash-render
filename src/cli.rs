//! Command-line argument parsing for the planned FLASH commands.
//!
//! The parser is pure and does not touch the file system or start subprocesses.
//! It expects arguments after the executable name. Parsing failures are invalid
//! invocation errors and correspond to process exit status 2 when the binary
//! wires this module in.

use std::error::Error;
use std::fmt;
use std::path::PathBuf;

/// Process exit status reserved for invalid command-line arguments or scenes.
pub const INVALID_ARGUMENTS_EXIT_CODE: u8 = 2;

/// Complete command-line help for the planned command surface.
pub const HELP_TEXT: &str = "flash — CPU motion graphics renderer\n\
\n\
Usage:\n\
  flash render <scene> -o <file>\n\
  flash frame <scene> --at <index> -o <file>\n\
  flash inspect <scene> [--json]\n\
\n\
Options:\n\
  -o, --output <file>  Output file for render or frame.\n\
      --at <index>     Zero-based frame index for frame.\n\
      --json           Emit machine-readable inspect JSON.\n\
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
    /// Output video path.
    pub output: PathBuf,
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
}

/// Arguments for `flash inspect SCENE [--json]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectArgs {
    /// Scene JSON path.
    pub scene: PathBuf,
    /// Whether machine-readable JSON output was requested.
    pub json: bool,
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
/// empty, and overflowing indices are rejected before any work starts.
pub fn parse<I, S>(args: I) -> Result<ParsedInvocation, ParseError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    if args.is_empty()
        || args
            .iter()
            .any(|argument| argument == "-h" || argument == "--help")
    {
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
        "render" => parse_render(rest)
            .map(Command::Render)
            .map(ParsedInvocation::Command),
        "frame" => parse_frame(rest)
            .map(Command::Frame)
            .map(ParsedInvocation::Command),
        "inspect" => parse_inspect(rest)
            .map(Command::Inspect)
            .map(ParsedInvocation::Command),
        _ if command.starts_with('-') => {
            Err(ParseError::new(format!("error: unknown flag '{command}'")))
        }
        _ => Err(ParseError::new(format!(
            "error: unknown command '{command}'"
        ))),
    }
}

fn parse_render(args: &[String]) -> Result<RenderArgs, ParseError> {
    let parsed = parse_render_like(args, "render", false)?;
    Ok(RenderArgs {
        scene: parsed.scene,
        output: parsed
            .output
            .ok_or_else(|| ParseError::new("error: render command requires -o <file>"))?,
    })
}

fn parse_frame(args: &[String]) -> Result<FrameArgs, ParseError> {
    let parsed = parse_render_like(args, "frame", true)?;
    Ok(FrameArgs {
        scene: parsed.scene,
        at: parsed
            .at
            .ok_or_else(|| ParseError::new("error: frame command requires --at <index>"))?,
        output: parsed
            .output
            .ok_or_else(|| ParseError::new("error: frame command requires -o <file>"))?,
    })
}

struct RenderLike {
    scene: PathBuf,
    at: Option<u32>,
    output: Option<PathBuf>,
}

fn parse_render_like(
    args: &[String],
    command: &str,
    frame_index_allowed: bool,
) -> Result<RenderLike, ParseError> {
    let mut scene: Option<PathBuf> = None;
    let mut at: Option<u32> = None;
    let mut output: Option<PathBuf> = None;
    let mut positional_only = false;
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();
        if !positional_only && argument == "--" {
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
            output = Some(PathBuf::from(value));
        } else if !positional_only && argument.starts_with("--output=") {
            if output.is_some() {
                return Err(ParseError::new(
                    "error: output option provided more than once",
                ));
            }
            output = Some(PathBuf::from(&argument[9..]));
        } else if !positional_only && argument.starts_with('-') {
            return Err(unknown_flag(command, argument));
        } else if scene.is_none() {
            scene = Some(PathBuf::from(argument));
        } else {
            return Err(ParseError::new(format!(
                "error: unexpected argument '{argument}' for {command} command"
            )));
        }
        index += 1;
    }

    let scene = scene
        .ok_or_else(|| ParseError::new(format!("error: {command} command requires <scene>")))?;
    Ok(RenderLike { scene, at, output })
}

fn parse_inspect(args: &[String]) -> Result<InspectArgs, ParseError> {
    let mut scene: Option<PathBuf> = None;
    let mut json = false;
    let mut positional_only = false;

    for argument in args {
        let argument = argument.as_str();
        if !positional_only && argument == "--" {
            positional_only = true;
        } else if !positional_only && argument == "--json" {
            if json {
                return Err(ParseError::new("error: --json provided more than once"));
            }
            json = true;
        } else if !positional_only && argument.starts_with('-') {
            return Err(unknown_flag("inspect", argument));
        } else if scene.is_none() {
            scene = Some(PathBuf::from(argument));
        } else {
            return Err(ParseError::new(format!(
                "error: unexpected argument '{argument}' for inspect command"
            )));
        }
    }

    Ok(InspectArgs {
        scene: scene.ok_or_else(|| ParseError::new("error: inspect command requires <scene>"))?,
        json,
    })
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
