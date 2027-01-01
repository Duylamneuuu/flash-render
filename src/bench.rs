//! Reproducible bootstrap renderer baselines.
//!
//! Bench measurements report raw observations only. They must identify the
//! toolchain, hardware, scene dimensions, checksum, repeat count and elapsed
//! wall time without making comparative speed claims.

use crate::bootstrap;
use std::hint::black_box;
use std::time::{Duration, Instant};

/// FNV-1a 64-bit offset basis used for deterministic frame checksums.
pub const FNV1A64_OFFSET: u64 = 0xcbf29ce484222325;
/// FNV-1a 64-bit prime used for deterministic frame checksums.
pub const FNV1A64_PRIME: u64 = 0x100000001b3;

/// Observed metrics for repeated in-memory bootstrap renders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BootstrapBaseline {
    width: usize,
    height: usize,
    frames: usize,
    repeats: u32,
    elapsed: Duration,
    checksum: u64,
}

impl BootstrapBaseline {
    /// Bootstrap frame width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Bootstrap frame height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Number of frames in one bootstrap render.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Number of complete renders included in the elapsed measurement.
    pub fn repeats(&self) -> u32 {
        self.repeats
    }

    /// Wall time spent rendering `repeats` complete bootstrap outputs.
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// FNV-1a 64-bit checksum of one complete canonical bootstrap output.
    pub fn checksum(&self) -> u64 {
        self.checksum
    }

    /// Checksum formatted as zero-padded lowercase hexadecimal.
    pub fn checksum_hex(&self) -> String {
        format!("{:016x}", self.checksum)
    }
}

/// Update a FNV-1a 64-bit checksum with bytes.
pub fn fnv1a64_update(mut checksum: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        checksum ^= u64::from(*byte);
        checksum = checksum.wrapping_mul(FNV1A64_PRIME);
    }
    checksum
}

/// Render the bootstrap once and return its byte length and FNV-1a checksum.
pub fn bootstrap_checksum() -> Result<(usize, u64), String> {
    let mut output = Vec::new();
    bootstrap::render(&mut output).map_err(|err| format!("bootstrap render failed: {err}"))?;
    let checksum = fnv1a64_update(FNV1A64_OFFSET, &output);
    Ok((output.len(), checksum))
}

/// Measure repeated bootstrap renders into memory.
///
/// The returned checksum covers one complete canonical output, while
/// `elapsed` covers exactly `repeats` complete render calls. A zero repeat
/// count is rejected because it cannot produce a meaningful baseline.
pub fn measure_bootstrap(repeats: u32) -> Result<BootstrapBaseline, String> {
    if repeats == 0 {
        return Err("repeats must be greater than zero".to_string());
    }

    let (output_len, checksum) = bootstrap_checksum()?;
    let expected_len = bootstrap::WIDTH * bootstrap::HEIGHT * bootstrap::FRAMES * 4;
    if output_len != expected_len {
        return Err(format!(
            "bootstrap output length {output_len} did not match expected {expected_len}"
        ));
    }

    let mut output = Vec::with_capacity(output_len);
    let start = Instant::now();
    for _ in 0..repeats {
        output.clear();
        bootstrap::render(&mut output).map_err(|err| format!("bootstrap render failed: {err}"))?;
        black_box(&output);
    }
    let elapsed = start.elapsed();

    Ok(BootstrapBaseline {
        width: bootstrap::WIDTH,
        height: bootstrap::HEIGHT,
        frames: bootstrap::FRAMES,
        repeats,
        elapsed,
        checksum,
    })
}
