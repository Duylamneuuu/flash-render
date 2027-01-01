//! Signed rectangles and end-exclusive viewport intersections.
//!
//! `Rect` uses a signed top-left origin with `+Y` down and unsigned width and
//! height. End coordinates are exclusive. All endpoint arithmetic widens to
//! `i64` before addition so extreme signed origins and `u32` dimensions cannot
//! overflow. A zero-sized rectangle is representable but never produces a
//! non-empty intersection.

/// An end-exclusive rectangle with signed origin and unsigned dimensions.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Exclusive horizontal end widened to `i64` before addition.
    pub fn end_x(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    /// Exclusive vertical end widened to `i64` before addition.
    pub fn end_y(&self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    /// Whether this rectangle has no area.
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Intersect two end-exclusive rectangles.
    ///
    /// Returns `None` for empty input, disjoint rectangles, and rectangles that
    /// merely touch along an edge or corner. The result keeps the signed origin
    /// and unsigned dimensions required by the geometry contract.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let start_x = i64::from(self.x).max(i64::from(other.x));
        let start_y = i64::from(self.y).max(i64::from(other.y));
        let end_x = self.end_x().min(other.end_x());
        let end_y = self.end_y().min(other.end_y());
        if end_x <= start_x || end_y <= start_y {
            return None;
        }

        let x = i32::try_from(start_x).ok()?;
        let y = i32::try_from(start_y).ok()?;
        let width = u32::try_from(end_x - start_x).ok()?;
        let height = u32::try_from(end_y - start_y).ok()?;
        Some(Rect {
            x,
            y,
            width,
            height,
        })
    }

    /// Clip this rectangle to a viewport whose top-left origin is `(0, 0)`.
    ///
    /// The viewport uses the same end-exclusive semantics and empty output
    /// rules as [`Rect::intersection`].
    pub fn intersect_viewport(&self, width: u32, height: u32) -> Option<Rect> {
        self.intersection(&Rect {
            x: 0,
            y: 0,
            width,
            height,
        })
    }
}
