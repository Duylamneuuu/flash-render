//! Bounded tightly packed RGBA8 frame storage.
//!
//! The canvas lane owns frame dimensions and byte layout. Frames are straight
//! RGBA8, sRGB, row-major, with four bytes per pixel and no row padding.

/// Maximum width or height accepted for one frame.
pub const MAX_AXIS: u32 = 8192;
/// Maximum number of pixels accepted for one frame.
pub const MAX_PIXELS: u64 = 16_777_216;
/// Bytes in one RGBA8 pixel.
pub const BYTES_PER_PIXEL: usize = 4;

/// A bounded, tightly packed RGBA8 frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

impl Frame {
    /// Allocate a zero-filled frame after validating axis, pixel-count, and
    /// byte-size bounds.
    ///
    /// Returns an error naming the failing field for zero dimensions, axes
    /// above [`MAX_AXIS`], pixel counts above [`MAX_PIXELS`], arithmetic
    /// overflow, or allocation failure. No storage is allocated before all
    /// dimension checks pass.
    pub fn new(width: u32, height: u32) -> Result<Frame, String> {
        if width == 0 {
            return Err("width must be greater than zero".to_string());
        }
        if height == 0 {
            return Err("height must be greater than zero".to_string());
        }
        if width > MAX_AXIS {
            return Err(format!("width {width} exceeds maximum {MAX_AXIS}"));
        }
        if height > MAX_AXIS {
            return Err(format!("height {height} exceeds maximum {MAX_AXIS}"));
        }

        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or_else(|| "pixels overflowed while multiplying width by height".to_string())?;
        if pixels > MAX_PIXELS {
            return Err(format!("pixels {pixels} exceeds maximum {MAX_PIXELS}"));
        }
        let len = usize::try_from(pixels)
            .ok()
            .and_then(|p| p.checked_mul(BYTES_PER_PIXEL))
            .ok_or_else(|| "frame byte size overflowed usize".to_string())?;

        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|err| format!("frame allocation failed for {len} bytes: {err}"))?;
        bytes.resize(len, 0);
        Ok(Frame {
            width,
            height,
            bytes,
        })
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Immutable tightly packed RGBA8 bytes in row-major order.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Mutable tightly packed RGBA8 bytes in row-major order.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// Immutable view of one pixel as four RGBA bytes, or `None` outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> Option<&[u8]> {
        let index = self.pixel_index(x, y)?;
        Some(&self.bytes[index..index + BYTES_PER_PIXEL])
    }

    /// Mutable view of one pixel as four RGBA bytes, or `None` outside the frame.
    pub fn pixel_mut(&mut self, x: u32, y: u32) -> Option<&mut [u8]> {
        let index = self.pixel_index(x, y)?;
        Some(&mut self.bytes[index..index + BYTES_PER_PIXEL])
    }

    fn pixel_index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some((y as usize * self.width as usize + x as usize) * BYTES_PER_PIXEL)
    }
}
