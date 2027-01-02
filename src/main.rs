use std::{env, process::ExitCode};

fn main() -> ExitCode {
    flash_render::cli::run(env::args().skip(1))
}
