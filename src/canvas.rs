//! Bounded tightly packed RGBA8 frame storage.
//!
//! The canvas lane owns frame dimensions and byte layout. Frames are straight
//! RGBA8, sRGB, row-major, with four bytes per pixel and no row padding.
//!
//! Subview composition uses the blend lane's scalar source-over row math.
//! Scratch buffers are explicitly prepared before reuse so pixels from an
//! earlier frame cannot leak into the next composition.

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

    /// Fill one end-exclusive horizontal span with `color`, clipping it to
    /// this frame. Returns the number of pixels written.
    ///
    /// `x_start` and `x_end` are signed 64-bit coordinates so callers can pass
    /// widened rectangle endpoints without a lossy cast. Inverted, empty and
    /// fully offscreen spans are valid no-ops rather than errors.
    pub fn fill_row_clipped(&mut self, y: i32, x_start: i64, x_end: i64, color: [u8; 4]) -> usize {
        if y < 0 || y >= self.height as i32 || x_end <= x_start {
            return 0;
        }
        let start = x_start.max(0);
        let end = x_end.min(i64::from(self.width));
        if end <= start {
            return 0;
        }

        let row_start = y as usize * self.width as usize;
        let pixel_count = (end - start) as usize;
        for x in start..end {
            let index = (row_start + x as usize) * BYTES_PER_PIXEL;
            self.bytes[index..index + BYTES_PER_PIXEL].copy_from_slice(&color);
        }
        pixel_count
    }

    /// Fill a signed end-exclusive rectangle with `color`, clipped to this
    /// frame. Returns the number of pixels written.
    pub fn fill_rect_clipped(&mut self, rect: crate::geometry::Rect, color: [u8; 4]) -> usize {
        let start_y = i64::from(rect.y).max(0);
        let end_y = rect.end_y().min(i64::from(self.height));
        if end_y <= start_y {
            return 0;
        }
        let mut written = 0;
        for y in start_y..end_y {
            written += self.fill_row_clipped(y as i32, i64::from(rect.x), rect.end_x(), color);
        }
        written
    }

    /// Copy a cropped source rectangle into this frame with raw byte semantics.
    ///
    /// The crop uses end-exclusive source coordinates. Its top-left corner is
    /// placed at `(dst_x, dst_y)` before clipping, so clipping the destination
    /// edge preserves the alignment of the remaining source pixels. Both the
    /// crop and destination are clipped; no blending, scaling or channel
    /// conversion occurs. Returns the number of pixels copied. Fully offscreen
    /// or empty copies are valid no-ops.
    pub fn blit_crop(
        &mut self,
        source: &Frame,
        crop: crate::geometry::Rect,
        dst_x: i32,
        dst_y: i32,
    ) -> usize {
        let crop_x = i64::from(crop.x);
        let crop_y = i64::from(crop.y);
        let dst_x64 = i64::from(dst_x);
        let dst_y64 = i64::from(dst_y);

        let src_x_start = crop_x.max(0).max(crop_x - dst_x64);
        let src_x_end = crop
            .end_x()
            .min(i64::from(source.width))
            .min(crop_x + i64::from(self.width) - dst_x64);
        let src_y_start = crop_y.max(0).max(crop_y - dst_y64);
        let src_y_end = crop
            .end_y()
            .min(i64::from(source.height))
            .min(crop_y + i64::from(self.height) - dst_y64);
        if src_x_end <= src_x_start || src_y_end <= src_y_start {
            return 0;
        }

        let width = (src_x_end - src_x_start) as usize;
        let byte_width = width * BYTES_PER_PIXEL;
        let mut copied = 0;
        for source_y in src_y_start..src_y_end {
            let out_y = dst_y64 + (source_y - crop_y);
            let out_x = dst_x64 + (src_x_start - crop_x);
            let source_index = (source_y as usize * source.width as usize + src_x_start as usize)
                * BYTES_PER_PIXEL;
            let dest_index =
                (out_y as usize * self.width as usize + out_x as usize) * BYTES_PER_PIXEL;
            self.bytes[dest_index..dest_index + byte_width]
                .copy_from_slice(&source.bytes[source_index..source_index + byte_width]);
            copied += width;
        }
        copied
    }

    /// Composite a source subview over this frame with clipping and global
    /// opacity, returning the number of overlapping pixels processed.
    ///
    /// Source pixel `(0, 0)` is placed at `(dst_x, dst_y)`; negative and
    /// positive overflow are clipped at this frame's edges. Each visible row
    /// uses [`crate::blend::composite_row_clipped`], so byte output matches
    /// scalar source-over composition exactly. Fully offscreen subviews are
    /// valid no-ops.
    pub fn composite_subview(
        &mut self,
        source: &Frame,
        dst_x: i32,
        dst_y: i32,
        opacity: u8,
    ) -> usize {
        let dst_y64 = i64::from(dst_y);
        let source_y_start = (-dst_y64).max(0);
        let source_y_end = i64::from(source.height).min(i64::from(self.height) - dst_y64);
        if source_y_end <= source_y_start {
            return 0;
        }

        let row_len = self.width as usize * BYTES_PER_PIXEL;
        let source_row_len = source.width as usize * BYTES_PER_PIXEL;
        let mut composited = 0;
        for source_y in source_y_start..source_y_end {
            let out_y = dst_y64 + source_y;
            let source_index = source_y as usize * source_row_len;
            let dest_index = out_y as usize * row_len;
            let source_row = &source.bytes[source_index..source_index + source_row_len];
            let dest_row = &mut self.bytes[dest_index..dest_index + row_len];
            composited += crate::blend::composite_row_clipped(dest_row, dst_x, source_row, opacity)
                .expect("frame row layout always satisfies row composition invariants");
        }
        composited
    }

    fn pixel_index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some((y as usize * self.width as usize + x as usize) * BYTES_PER_PIXEL)
    }
}

/// Reusable storage for temporary subview frames.
///
/// Calling [`ScratchBuffer::prepare`] is mandatory before reuse. When the
/// requested dimensions match the existing frame, its allocation is retained
/// and every byte is zeroed; otherwise a new bounded zeroed frame is installed
/// only after validation succeeds. This makes stale pixels impossible to read
/// through the scratch buffer even when a caller reuses it across frames.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScratchBuffer {
    frame: Option<Frame>,
}

impl ScratchBuffer {
    /// Create an empty scratch buffer with no allocation.
    pub fn new() -> ScratchBuffer {
        ScratchBuffer { frame: None }
    }

    /// Immutable access to the currently prepared frame, if one exists.
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    /// Prepare a zeroed frame of the requested dimensions for reuse.
    ///
    /// Same-size reuse preserves the existing allocation but clears all bytes.
    /// Failed dimension validation leaves any previously prepared frame
    /// untouched. The returned frame is guaranteed not to contain bytes from
    /// earlier uses.
    pub fn prepare(&mut self, width: u32, height: u32) -> Result<&mut Frame, String> {
        let same_size = self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.width == width && frame.height == height);
        if same_size {
            let frame = self
                .frame
                .as_mut()
                .expect("same-size scratch frame must exist");
            frame.bytes.fill(0);
        } else {
            self.frame = Some(Frame::new(width, height)?);
        }
        Ok(self
            .frame
            .as_mut()
            .expect("scratch frame exists after preparation"))
    }
}
