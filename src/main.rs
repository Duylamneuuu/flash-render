use std::{env, io, process::ExitCode};

fn main() -> ExitCode {
    match env::args().nth(1).as_deref() {
        Some("bootstrap") => match flash_render::bootstrap::render(&mut io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Output failed: {error}");
                ExitCode::FAILURE
            }
        },
        None | Some("-h" | "--help") => {
            println!("flash bootstrap  Emit 24 RGBA8 frames at 160x90 to stdout");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Unknown command. See flash --help");
            ExitCode::from(2)
        }
    }
}
