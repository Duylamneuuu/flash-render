use flash_render::bench::measure_bootstrap;

fn main() {
    let repeats = match std::env::args().nth(1) {
        Some(value) => match value.parse::<u32>() {
            Ok(repeats) => repeats,
            Err(err) => {
                eprintln!("invalid repeat count {value:?}: {err}");
                std::process::exit(2);
            }
        },
        None => 20,
    };
    match measure_bootstrap(repeats) {
        Ok(report) => println!(
            "{{\"width\":{},\"height\":{},\"frames\":{},\"repeats\":{},\"elapsed_ns\":{},\"checksum\":\"{}\"}}",
            report.width(),
            report.height(),
            report.frames(),
            report.repeats(),
            report.elapsed().as_nanos(),
            report.checksum_hex()
        ),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}
