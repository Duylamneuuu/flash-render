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

    /// Transform this rectangle and return its conservative end-exclusive
    /// integer bounds.
    pub fn transformed_bounds(&self, transform: &AffineTransform) -> Result<Rect, String> {
        transform.transform_rect_bounds(self)
    }
}

/// A finite continuous rectangle with non-negative dimensions.
///
/// Scene positions and group clip boxes are fractional. `FloatRect` keeps
/// those coordinates exact until a caller explicitly asks for conservative
/// end-exclusive integer pixel bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl FloatRect {
    /// Create a finite continuous rectangle with non-negative dimensions.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, String> {
        if !x.is_finite() || !y.is_finite() {
            return Err("continuous rectangle origin must be finite".to_string());
        }
        if !width.is_finite() || !height.is_finite() {
            return Err("continuous rectangle dimensions must be finite".to_string());
        }
        if width < 0.0 || height < 0.0 {
            return Err("continuous rectangle dimensions must be non-negative".to_string());
        }
        Ok(FloatRect {
            x,
            y,
            width,
            height,
        })
    }

    /// Exclusive horizontal end.
    pub fn end_x(&self) -> f64 {
        self.x + self.width
    }

    /// Exclusive vertical end.
    pub fn end_y(&self) -> f64 {
        self.y + self.height
    }

    /// Whether this rectangle has no area.
    pub fn is_empty(&self) -> bool {
        self.width == 0.0 || self.height == 0.0
    }

    /// Transform this rectangle and return its conservative end-exclusive
    /// integer bounds.
    pub fn transformed_bounds(&self, transform: &AffineTransform) -> Result<Rect, String> {
        transform.transform_float_rect_bounds(self)
    }
}

/// A deterministic union of conservative end-exclusive dirty rectangles.
///
/// Rectangles are stored in sorted order with exact duplicates and nested
/// rectangles removed. Partial overlaps are retained instead of being merged
/// into a larger bounding rectangle, so callers can avoid unnecessary repaint
/// work while every inserted pixel remains covered.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DirtyRegion {
    rects: Vec<Rect>,
}

impl DirtyRegion {
    /// An empty region.
    pub fn empty() -> Self {
        DirtyRegion { rects: Vec::new() }
    }

    /// Whether no pixels are dirty.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Number of stored conservative rectangles.
    pub fn len(&self) -> usize {
        self.rects.len()
    }

    /// Stored rectangles in deterministic sorted order.
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    /// Add one end-exclusive rectangle. Empty rectangles are ignored.
    pub fn add_rect(&mut self, rect: Rect) {
        if rect.is_empty()
            || self
                .rects
                .iter()
                .any(|existing| rect_contains(existing, &rect))
        {
            return;
        }
        self.rects
            .retain(|existing| !rect_contains(&rect, existing));
        self.rects.push(rect);
        self.rects
            .sort_by_key(|rect| (rect.x, rect.y, rect.width, rect.height));
    }

    /// Add every rectangle from `other`.
    pub fn union_with(&mut self, other: &DirtyRegion) {
        for rect in other.rects() {
            self.add_rect(*rect);
        }
    }

    /// Return the region clipped to an end-exclusive rectangle.
    pub fn intersection(&self, clip: &Rect) -> DirtyRegion {
        let mut result = DirtyRegion::empty();
        for rect in self.rects() {
            if let Some(clipped) = rect.intersection(clip) {
                result.add_rect(clipped);
            }
        }
        result
    }

    /// Return the region clipped to a viewport whose top-left origin is `(0, 0)`.
    pub fn intersect_viewport(&self, width: u32, height: u32) -> DirtyRegion {
        self.intersection(&Rect {
            x: 0,
            y: 0,
            width,
            height,
        })
    }

    /// Whether an integer pixel coordinate is inside any dirty rectangle.
    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        self.rects.iter().any(|rect| {
            i64::from(x) >= i64::from(rect.x)
                && i64::from(x) < rect.end_x()
                && i64::from(y) >= i64::from(rect.y)
                && i64::from(y) < rect.end_y()
        })
    }
}

fn rect_contains(outer: &Rect, inner: &Rect) -> bool {
    inner.is_empty()
        || (!outer.is_empty()
            && i64::from(inner.x) >= i64::from(outer.x)
            && i64::from(inner.y) >= i64::from(outer.y)
            && inner.end_x() <= outer.end_x()
            && inner.end_y() <= outer.end_y())
}

/// Compute conservative dirty pixels for a moving local rectangle.
///
/// The region covers the rectangle's previous and current endpoint positions
/// after their respective affine transforms. Endpoint coverage is what an
/// incremental frame renderer needs: pixels vacated since the previous frame
/// and pixels occupied in the current frame must both be repainted. Empty
/// endpoint rectangles are omitted. Transformed bounds use the same outward
/// integer rounding as [`AffineTransform::transform_float_rect_bounds`], so
/// rotated edges never lose partially covered pixels.
pub fn transformed_dirty_region(
    previous_local: &FloatRect,
    current_local: &FloatRect,
    previous_transform: &AffineTransform,
    current_transform: &AffineTransform,
) -> Result<DirtyRegion, String> {
    let mut region = DirtyRegion::empty();
    if !previous_local.is_empty() {
        region.add_rect(previous_local.transformed_bounds(previous_transform)?);
    }
    if !current_local.is_empty() {
        region.add_rect(current_local.transformed_bounds(current_transform)?);
    }
    Ok(region)
}

/// One finite root-space point in a geometry debug overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugPoint {
    pub x: f64,
    pub y: f64,
}

/// Machine-readable debug guides for one transformed rectangular shape.
///
/// `outline` contains the exact transformed local corners in root coordinates
/// in clockwise local order: top-left, top-right, bottom-right, bottom-left.
/// `bounds` is the conservative end-exclusive integer pixel footprint after
/// any caller-supplied group clipping. The outline is continuous and exact;
/// the bounds are the outward integer coverage used for raster invalidation.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeDebugOverlay {
    pub outline: [DebugPoint; 4],
    pub bounds: Option<Rect>,
}

impl ShapeDebugOverlay {
    /// Serialize the overlay as stable compact JSON with finite numeric
    /// coordinates. This is intended for diagnostics consumed by agents and
    /// preview tooling; it is not part of the scene document format.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"outline\":[");
        for (index, point) in self.outline.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str("{\"x\":");
            out.push_str(&point.x.to_string());
            out.push_str(",\"y\":");
            out.push_str(&point.y.to_string());
            out.push('}');
        }
        out.push_str("],\"bounds\":");
        match self.bounds {
            Some(bounds) => {
                out.push_str("{\"x\":");
                out.push_str(&bounds.x.to_string());
                out.push_str(",\"y\":");
                out.push_str(&bounds.y.to_string());
                out.push_str(",\"width\":");
                out.push_str(&bounds.width.to_string());
                out.push_str(",\"height\":");
                out.push_str(&bounds.height.to_string());
                out.push('}');
            }
            None => out.push_str("null"),
        }
        out.push('}');
        out
    }
}

/// Build exact root-space debug guides for a rectangular shape under one
/// affine transform.
///
/// A non-empty shape also carries its conservative integer transformed bounds.
/// An empty shape keeps its degenerate outline for diagnostics but has no
/// pixel bounds.
pub fn shape_debug_overlay(
    shape: &FloatRect,
    transform: &AffineTransform,
) -> Result<ShapeDebugOverlay, String> {
    let corners = [
        (shape.x, shape.y),
        (shape.end_x(), shape.y),
        (shape.end_x(), shape.end_y()),
        (shape.x, shape.end_y()),
    ];
    let mut outline = [DebugPoint { x: 0.0, y: 0.0 }; 4];
    for (index, (x, y)) in corners.into_iter().enumerate() {
        let (x, y) = transform.transform_point(x, y)?;
        outline[index] = DebugPoint { x, y };
    }
    let bounds = if shape.is_empty() {
        None
    } else {
        Some(shape.transformed_bounds(transform)?)
    };
    Ok(ShapeDebugOverlay { outline, bounds })
}

/// Transform and conservative clip state for one point in a group hierarchy.
///
/// `local_to_root` maps coordinates in the current group's local space into
/// root frame coordinates. `clip` is the intersection of conservative integer
/// bounds for every ancestor clip box. It is intentionally conservative: a
/// rotated exact clip is represented by the smallest end-exclusive integer
/// rectangle containing it, never by an inward-rounded rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupTransformContext {
    local_to_root: AffineTransform,
    clip: Option<Rect>,
}

impl GroupTransformContext {
    /// Create root state for an end-exclusive frame viewport.
    pub fn root(width: u32, height: u32) -> Self {
        let clip = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        GroupTransformContext {
            local_to_root: AffineTransform::IDENTITY,
            clip: if clip.is_empty() { None } else { Some(clip) },
        }
    }

    /// Enter a group whose optional affine transform applies to child
    /// coordinates before the group's `(x, y)` translation.
    ///
    /// `width` and `height` are the group's local end-exclusive clip box.
    /// Empty clips stay representable but make every child bound empty.
    pub fn enter_group(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        transform: Option<&AffineTransform>,
    ) -> Result<Self, String> {
        let translation = AffineTransform::translation(x, y)?;
        let local_to_parent = match transform {
            Some(transform) => transform.then(&translation)?,
            None => translation,
        };
        let local_to_root = local_to_parent.then(&self.local_to_root)?;
        let local_clip = FloatRect::new(0.0, 0.0, width, height)?;
        let clip = if local_clip.is_empty() {
            None
        } else {
            let transformed_clip = local_clip.transformed_bounds(&local_to_root)?;
            match (self.clip, transformed_clip) {
                (Some(parent), child) => parent.intersection(&child),
                (None, _) => None,
            }
        };
        Ok(GroupTransformContext {
            local_to_root,
            clip,
        })
    }

    /// Transform mapping current group-local coordinates into root coordinates.
    pub fn local_to_root(&self) -> &AffineTransform {
        &self.local_to_root
    }

    /// Conservative end-exclusive integer clip in root coordinates.
    pub fn clip(&self) -> Option<Rect> {
        self.clip
    }

    /// Transform a child rectangle into conservative root integer bounds and
    /// intersect those bounds with every propagated group clip.
    ///
    /// The result is `None` for an empty child or a child completely outside
    /// the conservative clip. Positive-area output may be larger than the
    /// exact rotated coverage but is never smaller.
    pub fn child_bounds(&self, child: &FloatRect) -> Result<Option<Rect>, String> {
        if child.is_empty() {
            return Ok(None);
        }
        let bounds = child.transformed_bounds(&self.local_to_root)?;
        Ok(match self.clip {
            Some(clip) => bounds.intersection(&clip),
            None => None,
        })
    }

    /// Build exact root-space debug guides for a child rectangle in this
    /// nested group context.
    ///
    /// The outline follows the full `local_to_root` transform, including
    /// rotation and nested translations. `bounds` uses the same conservative
    /// clipping as [`Self::child_bounds`], so guide coordinates can be checked
    /// directly against the pixels an incremental renderer would invalidate.
    pub fn debug_overlay(&self, child: &FloatRect) -> Result<ShapeDebugOverlay, String> {
        let mut overlay = shape_debug_overlay(child, &self.local_to_root)?;
        overlay.bounds = match (overlay.bounds, self.clip) {
            (Some(bounds), Some(clip)) => bounds.intersection(&clip),
            _ => None,
        };
        Ok(overlay)
    }
}

/// A finite 2D affine transform using the matrix convention
/// `x' = a*x + c*y + e` and `y' = b*x + d*y + f`.
///
/// Transform coefficients are `f64` because rotation, scaling and inverse
/// matrices are not generally integral. Forward transforms may be singular;
/// singularity is reported explicitly by [`AffineTransform::inverse`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl AffineTransform {
    /// The identity transform.
    pub const IDENTITY: AffineTransform = AffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Create a transform with finite coefficients.
    pub fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Result<Self, String> {
        let transform = AffineTransform { a, b, c, d, e, f };
        transform.validate()?;
        Ok(transform)
    }

    /// Create a translation by `(tx, ty)`.
    pub fn translation(tx: f64, ty: f64) -> Result<Self, String> {
        Self::new(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    /// Create an axis-aligned scaling transform.
    pub fn scaling(sx: f64, sy: f64) -> Result<Self, String> {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// Create a counter-clockwise rotation in radians in the renderer's
    /// rightward/`+Y` down coordinate plane.
    ///
    /// Exact integral multiples of `FRAC_PI_2` use canonical zero and signed-one
    /// coefficients so their transformed bounds do not depend on libm roundoff.
    pub fn rotation(radians: f64) -> Result<Self, String> {
        if !radians.is_finite() {
            return Err("rotation angle must be finite".to_string());
        }
        let quarter_turns = radians / std::f64::consts::FRAC_PI_2;
        let exact_quarter_turn = quarter_turns.fract() == 0.0
            && quarter_turns.abs() < 9.0e15
            && quarter_turns * std::f64::consts::FRAC_PI_2 == radians;
        let (sin, cos) = if exact_quarter_turn {
            match (quarter_turns as i64).rem_euclid(4) {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                2 => (0.0, -1.0),
                _ => (-1.0, 0.0),
            }
        } else {
            (radians.sin(), radians.cos())
        };
        Self::new(cos, -sin, sin, cos, 0.0, 0.0)
    }

    /// Matrix determinant `a*d - b*c`.
    pub fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Compose this transform with `next`, applying `self` first and `next`
    /// second. Returns an error if the composed coefficients are not finite.
    pub fn then(&self, next: &AffineTransform) -> Result<AffineTransform, String> {
        AffineTransform::new(
            next.a * self.a + next.c * self.b,
            next.b * self.a + next.d * self.b,
            next.a * self.c + next.c * self.d,
            next.b * self.c + next.d * self.d,
            next.a * self.e + next.c * self.f + next.e,
            next.b * self.e + next.d * self.f + next.f,
        )
        .map_err(|_| "composed affine transform is not finite".to_string())
    }

    /// Return the inverse transform, or an explicit error for a singular or
    /// numerically unrepresentable matrix.
    pub fn inverse(&self) -> Result<AffineTransform, String> {
        let determinant = self.determinant();
        if determinant == 0.0 {
            return Err("singular affine transform has no inverse".to_string());
        }
        if !determinant.is_finite() {
            return Err("affine transform determinant is not finite".to_string());
        }
        let inverse_a = self.d / determinant;
        let inverse_b = -self.b / determinant;
        let inverse_c = -self.c / determinant;
        let inverse_d = self.a / determinant;
        let inverse_e = -(inverse_a * self.e + inverse_c * self.f);
        let inverse_f = -(inverse_b * self.e + inverse_d * self.f);
        AffineTransform::new(
            inverse_a, inverse_b, inverse_c, inverse_d, inverse_e, inverse_f,
        )
        .map_err(|_| "affine transform inverse is not finite".to_string())
    }

    /// Transform one finite point.
    pub fn transform_point(&self, x: f64, y: f64) -> Result<(f64, f64), String> {
        if !x.is_finite() || !y.is_finite() {
            return Err("point coordinates must be finite".to_string());
        }
        let out_x = self.a * x + self.c * y + self.e;
        let out_y = self.b * x + self.d * y + self.f;
        if !out_x.is_finite() || !out_y.is_finite() {
            return Err("transformed point is not finite".to_string());
        }
        Ok((out_x, out_y))
    }

    /// Transform the four integer rectangle corners and return the smallest
    /// end-exclusive integer rectangle containing their bounds.
    ///
    /// The actual extrema are floored/ceiled without a proximity snap so a
    /// genuine fractional edge can never be rounded inward. The result errors
    /// if any transformed coordinate is non-finite, its origin leaves the
    /// signed `i32` range, or its width/height exceeds `u32`.
    pub fn transform_rect_bounds(&self, rect: &Rect) -> Result<Rect, String> {
        self.transform_corner_bounds(
            f64::from(rect.x),
            f64::from(rect.y),
            rect.end_x() as f64,
            rect.end_y() as f64,
        )
    }

    /// Transform the four continuous rectangle corners and return the smallest
    /// end-exclusive integer rectangle containing their bounds.
    ///
    /// The same outward floor/ceil rule as [`Self::transform_rect_bounds`]
    /// applies, so fractional input edges never lose coverage.
    pub fn transform_float_rect_bounds(&self, rect: &FloatRect) -> Result<Rect, String> {
        self.transform_corner_bounds(rect.x, rect.y, rect.end_x(), rect.end_y())
    }

    fn transform_corner_bounds(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Result<Rect, String> {
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (x, y) in corners {
            let (x, y) = self.transform_point(x, y)?;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }

        let start_x = min_x.floor();
        let start_y = min_y.floor();
        let end_x = max_x.ceil();
        let end_y = max_y.ceil();
        if start_x < f64::from(i32::MIN)
            || start_x > f64::from(i32::MAX)
            || start_y < f64::from(i32::MIN)
            || start_y > f64::from(i32::MAX)
        {
            return Err("transformed rectangle origin is outside i32 range".to_string());
        }
        let width = end_x - start_x;
        let height = end_y - start_y;
        if !(0.0..=f64::from(u32::MAX)).contains(&width)
            || !(0.0..=f64::from(u32::MAX)).contains(&height)
        {
            return Err("transformed rectangle dimensions exceed u32 range".to_string());
        }

        Ok(Rect {
            x: start_x as i32,
            y: start_y as i32,
            width: width as u32,
            height: height as u32,
        })
    }

    fn validate(&self) -> Result<(), String> {
        if [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|value| value.is_finite())
        {
            Ok(())
        } else {
            Err("affine transform coefficients must be finite".to_string())
        }
    }
}
