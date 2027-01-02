//! Bounded tightly packed RGBA8 frame storage.
//!
//! The canvas lane owns frame dimensions and byte layout. Frames are straight
//! RGBA8, sRGB, row-major, with four bytes per pixel and no row padding.
//!
//! Subview composition uses the blend lane's scalar source-over row math.
//! Scratch buffers are explicitly prepared before reuse so pixels from an
//! earlier frame cannot leak into the next composition. Allocation limits and
//! reference peak working sets are audited in `docs/canvas/memory-audit.md`.

/// Maximum width or height accepted for one frame.
pub const MAX_AXIS: u32 = 8192;
/// Maximum number of pixels accepted for one frame.
pub const MAX_PIXELS: u64 = 16_777_216;
/// Bytes in one RGBA8 pixel.
pub const BYTES_PER_PIXEL: usize = 4;

/// Return the exact tightly packed byte size for a valid frame without
/// allocating it.
///
/// The dimension validation and error naming match [`Frame::new`]. This lets
/// a caller reject an oversized render plan before any frame or worker
/// allocation is attempted.
pub fn frame_byte_len(width: u32, height: u32) -> Result<usize, String> {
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
    usize::try_from(pixels)
        .ok()
        .and_then(|p| p.checked_mul(BYTES_PER_PIXEL))
        .ok_or_else(|| "frame byte size overflowed usize".to_string())
}

/// Checked upper-bound estimate for frame pixel memory in one streaming
/// parallel render.
///
/// `in_flight_frames` is capped by both the configured maximum and the scene
/// frame count because the executor never stores future frames. Similarly,
/// `active_workers` is capped by the frame count and in-flight capacity: extra
/// configured workers may be spawned, but they cannot hold frame scratch while
/// no frame is assigned. `frame_slots` is `in_flight_frames +
/// active_workers * scratch_frames_per_worker`, where each output frame is
/// already counted once in the in-flight portion.
///
/// The estimate covers only tightly packed frame/scratch pixel buffers owned
/// by the canvas lane. It deliberately excludes thread stacks, encoded output,
/// source assets, allocator bookkeeping and scene metadata; integrations must
/// budget those separately. `total_bytes` uses checked arithmetic and reports
/// overflow instead of wrapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderMemoryEstimate {
    /// Tightly packed bytes in one output frame.
    pub frame_bytes: usize,
    /// Maximum frames that can be assigned or awaiting ordered output.
    pub in_flight_frames: usize,
    /// Maximum workers that can simultaneously render a frame.
    pub active_workers: usize,
    /// Total output plus scratch frame slots in the upper-bound estimate.
    pub frame_slots: usize,
    /// Checked total frame and scratch pixel bytes.
    pub total_bytes: usize,
}

/// Estimate streaming render frame memory using checked arithmetic.
///
/// `frame_count`, `workers` and `max_inflight` must be nonzero.
/// `scratch_frames_per_worker` counts additional full-frame temporary buffers
/// each rendering worker may hold; pass zero when rendering uses no full-frame
/// scratch. The total does not multiply by `frame_count` because frames are
/// streamed rather than retained for the whole scene.
pub fn estimate_render_memory(
    width: u32,
    height: u32,
    frame_count: u32,
    workers: usize,
    max_inflight: usize,
    scratch_frames_per_worker: usize,
) -> Result<RenderMemoryEstimate, String> {
    if frame_count == 0 {
        return Err("frame_count must be greater than zero".to_string());
    }
    if workers == 0 {
        return Err("workers must be greater than zero".to_string());
    }
    if max_inflight == 0 {
        return Err("max_inflight must be greater than zero".to_string());
    }

    let frame_bytes = frame_byte_len(width, height)?;
    let frame_count =
        usize::try_from(frame_count).map_err(|_| "frame_count does not fit usize".to_string())?;
    let in_flight_frames = max_inflight.min(frame_count);
    let active_workers = workers.min(in_flight_frames);
    let scratch_slots = active_workers
        .checked_mul(scratch_frames_per_worker)
        .ok_or_else(|| "scratch frame slot count overflowed usize".to_string())?;
    let frame_slots = in_flight_frames
        .checked_add(scratch_slots)
        .ok_or_else(|| "total frame slot count overflowed usize".to_string())?;
    let total_bytes = frame_slots
        .checked_mul(frame_bytes)
        .ok_or_else(|| "estimated render memory overflowed usize".to_string())?;

    Ok(RenderMemoryEstimate {
        frame_bytes,
        in_flight_frames,
        active_workers,
        frame_slots,
        total_bytes,
    })
}

/// Estimate streaming render frame memory and reject it when it exceeds the
/// configured byte budget.
///
/// The error is produced before any frame allocation or worker spawn would be
/// started by the caller. An exactly equal budget is accepted.
pub fn validate_render_memory_budget(
    width: u32,
    height: u32,
    frame_count: u32,
    workers: usize,
    max_inflight: usize,
    scratch_frames_per_worker: usize,
    budget_bytes: usize,
) -> Result<RenderMemoryEstimate, String> {
    let estimate = estimate_render_memory(
        width,
        height,
        frame_count,
        workers,
        max_inflight,
        scratch_frames_per_worker,
    )?;
    if estimate.total_bytes > budget_bytes {
        return Err(format!(
            "estimated render memory {} bytes exceeds configured budget {budget_bytes} bytes before spawning workers ({} frame slots of {} bytes)",
            estimate.total_bytes, estimate.frame_slots, estimate.frame_bytes
        ));
    }
    Ok(estimate)
}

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
        let len = frame_byte_len(width, height)?;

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

/// Lease token for one live tile in a [`TilePool`].
///
/// Leases are opaque, inexpensive identifiers. They become invalid after
/// release or reuse and are rejected by every pool operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileLease {
    pool_id: u64,
    slot: usize,
    generation: u64,
}

#[derive(Debug)]
struct TileSlot {
    generation: u64,
    live: bool,
    width: u32,
    height: u32,
    logical_len: usize,
    bytes: Vec<u8>,
}

impl TileSlot {
    fn validate_lease(&self, lease: TileLease, slot: usize, pool_id: u64) -> Result<(), String> {
        if lease.pool_id != pool_id || lease.slot != slot || lease.generation != self.generation {
            return Err("tile lease is stale or belongs to a different pool".to_string());
        }
        if !self.live {
            return Err("tile lease is not live".to_string());
        }
        Ok(())
    }
}

/// Bounded reusable storage for fixed-capacity RGBA tiles.
///
/// The pool is configured with the maximum logical dimensions of one tile.
/// Edge tiles of an odd-sized image may borrow smaller logical dimensions;
/// their bytes remain tightly packed using their logical row width. Idle tile
/// allocations are reused, while total allocated capacity never exceeds
/// `max_bytes`. Logical live bytes count only borrowed tiles' visible
/// `width * height * 4` bytes; allocated bytes count fixed tile capacity.
///
/// Borrowing always zeroes the visible bytes before returning the lease, so
/// pixels from a previous use cannot leak through this storage.
#[derive(Debug)]
pub struct TilePool {
    pool_id: u64,
    tile_width: u32,
    tile_height: u32,
    tile_capacity_bytes: usize,
    max_bytes: usize,
    allocated_bytes: usize,
    live_bytes: usize,
    live_capacity_bytes: usize,
    peak_live_bytes: usize,
    slots: Vec<TileSlot>,
}

impl TilePool {
    /// Create an empty pool whose largest tile is `tile_width` by
    /// `tile_height`. `max_bytes` bounds total allocated tile capacity and
    /// must fit at least one tile.
    pub fn new(tile_width: u32, tile_height: u32, max_bytes: usize) -> Result<Self, String> {
        let tile_capacity_bytes = validate_tile_dimensions(tile_width, tile_height, "tile")?;
        if max_bytes < tile_capacity_bytes {
            return Err(format!(
                "max bytes {max_bytes} is below one tile capacity {tile_capacity_bytes}"
            ));
        }
        Ok(TilePool {
            pool_id: next_pool_id(),
            tile_width,
            tile_height,
            tile_capacity_bytes,
            max_bytes,
            allocated_bytes: 0,
            live_bytes: 0,
            live_capacity_bytes: 0,
            peak_live_bytes: 0,
            slots: Vec::new(),
        })
    }

    /// Maximum logical tile dimensions.
    pub fn tile_dimensions(&self) -> (u32, u32) {
        (self.tile_width, self.tile_height)
    }

    /// Total configured byte bound for tile allocations.
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Total fixed-capacity bytes currently allocated by the pool.
    pub fn allocated_bytes(&self) -> usize {
        self.allocated_bytes
    }

    /// Visible logical bytes currently borrowed.
    pub fn live_bytes(&self) -> usize {
        self.live_bytes
    }

    /// Fixed-capacity bytes currently borrowed.
    pub fn live_capacity_bytes(&self) -> usize {
        self.live_capacity_bytes
    }

    /// Highest visible logical live byte count observed since construction.
    pub fn peak_live_bytes(&self) -> usize {
        self.peak_live_bytes
    }

    /// Number of live borrowed tiles.
    pub fn live_tiles(&self) -> usize {
        self.slots.iter().filter(|slot| slot.live).count()
    }

    /// Borrow a zeroed tile with logical dimensions no larger than the
    /// pool's fixed tile dimensions.
    ///
    /// An idle fixed-capacity allocation is reused when available. Otherwise
    /// a new one is allocated only if the configured total byte bound permits
    /// it. Validation or allocation failure leaves the pool unchanged.
    pub fn borrow(&mut self, width: u32, height: u32) -> Result<TileLease, String> {
        if width == 0 || height == 0 {
            return Err("borrowed tile dimensions must be greater than zero".to_string());
        }
        if width > self.tile_width || height > self.tile_height {
            return Err(format!(
                "borrowed tile {width}x{height} exceeds pool tile {}x{}",
                self.tile_width, self.tile_height
            ));
        }
        let logical_len = usize::try_from(u64::from(width) * u64::from(height))
            .ok()
            .and_then(|pixels| pixels.checked_mul(BYTES_PER_PIXEL))
            .ok_or_else(|| "borrowed tile byte size overflowed usize".to_string())?;

        if let Some(index) = self.slots.iter().position(|slot| !slot.live) {
            let generation = self.slots[index].generation + 1;
            let slot = &mut self.slots[index];
            slot.generation = generation;
            slot.live = true;
            slot.width = width;
            slot.height = height;
            slot.logical_len = logical_len;
            slot.bytes[..logical_len].fill(0);
            self.live_bytes += logical_len;
            self.live_capacity_bytes += self.tile_capacity_bytes;
            self.peak_live_bytes = self.peak_live_bytes.max(self.live_bytes);
            return Ok(TileLease {
                pool_id: self.pool_id,
                slot: index,
                generation,
            });
        }

        if self.allocated_bytes + self.tile_capacity_bytes > self.max_bytes {
            return Err(format!(
                "tile pool byte bound {} would be exceeded",
                self.max_bytes
            ));
        }
        self.slots
            .try_reserve_exact(1)
            .map_err(|err| format!("tile slot allocation failed: {err}"))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(self.tile_capacity_bytes)
            .map_err(|err| {
                format!(
                    "tile allocation failed for {} bytes: {err}",
                    self.tile_capacity_bytes
                )
            })?;
        bytes.resize(self.tile_capacity_bytes, 0);

        let index = self.slots.len();
        self.slots.push(TileSlot {
            generation: 1,
            live: true,
            width,
            height,
            logical_len,
            bytes,
        });
        self.allocated_bytes += self.tile_capacity_bytes;
        self.live_bytes += logical_len;
        self.live_capacity_bytes += self.tile_capacity_bytes;
        self.peak_live_bytes = self.peak_live_bytes.max(self.live_bytes);
        Ok(TileLease {
            pool_id: self.pool_id,
            slot: index,
            generation: 1,
        })
    }

    /// Release a live tile back to the pool. Releasing a stale, foreign or
    /// already released lease is an explicit error.
    pub fn release(&mut self, lease: TileLease) -> Result<(), String> {
        let slot = self.slot_mut(lease)?;
        slot.live = false;
        self.live_bytes -= slot.logical_len;
        self.live_capacity_bytes -= self.tile_capacity_bytes;
        Ok(())
    }

    /// Logical dimensions of a live borrowed tile.
    pub fn dimensions(&self, lease: TileLease) -> Result<(u32, u32), String> {
        let slot = self.slot(lease)?;
        Ok((slot.width, slot.height))
    }

    /// Visible tightly packed RGBA bytes of a live borrowed tile.
    pub fn bytes(&self, lease: TileLease) -> Result<&[u8], String> {
        let slot = self.slot(lease)?;
        Ok(&slot.bytes[..slot.logical_len])
    }

    /// Mutable visible tightly packed RGBA bytes of a live borrowed tile.
    pub fn bytes_mut(&mut self, lease: TileLease) -> Result<&mut [u8], String> {
        let slot = self.slot_mut(lease)?;
        Ok(&mut slot.bytes[..slot.logical_len])
    }

    fn slot(&self, lease: TileLease) -> Result<&TileSlot, String> {
        let slot = self
            .slots
            .get(lease.slot)
            .ok_or_else(|| "tile lease is stale or belongs to a different pool".to_string())?;
        slot.validate_lease(lease, lease.slot, self.pool_id)?;
        Ok(slot)
    }

    fn slot_mut(&mut self, lease: TileLease) -> Result<&mut TileSlot, String> {
        let pool_id = self.pool_id;
        let slot = self
            .slots
            .get_mut(lease.slot)
            .ok_or_else(|| "tile lease is stale or belongs to a different pool".to_string())?;
        slot.validate_lease(lease, lease.slot, pool_id)?;
        Ok(slot)
    }
}

fn validate_tile_dimensions(width: u32, height: u32, label: &str) -> Result<usize, String> {
    if width == 0 {
        return Err(format!("{label} width must be greater than zero"));
    }
    if height == 0 {
        return Err(format!("{label} height must be greater than zero"));
    }
    if width > MAX_AXIS {
        return Err(format!("{label} width {width} exceeds maximum {MAX_AXIS}"));
    }
    if height > MAX_AXIS {
        return Err(format!(
            "{label} height {height} exceeds maximum {MAX_AXIS}"
        ));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| format!("{label} pixels overflowed while multiplying width by height"))?;
    if pixels > MAX_PIXELS {
        return Err(format!(
            "{label} pixels {pixels} exceeds maximum {MAX_PIXELS}"
        ));
    }
    usize::try_from(pixels)
        .ok()
        .and_then(|p| p.checked_mul(BYTES_PER_PIXEL))
        .ok_or_else(|| format!("{label} byte size overflowed usize"))
}

fn next_pool_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_POOL_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_POOL_ID.fetch_add(1, Ordering::Relaxed)
}
