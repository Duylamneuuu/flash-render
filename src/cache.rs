//! Frame-range cache dependency keys and invalidation rules.
//!
//! Cache ranges are half-open: `start` is included and `end` is excluded.
//! The rules are conservative at frame granularity. If identity inputs do not
//! prove a frame is unaffected, that frame is invalidated.

use std::collections::{BTreeMap, BTreeSet};

/// A non-empty half-open frame range `[start, end)`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FrameRange {
    start: u32,
    end: u32,
}

impl FrameRange {
    /// Create a half-open range. `end` must be greater than `start`.
    pub fn new(start: u32, end: u32) -> Result<FrameRange, String> {
        if end <= start {
            return Err(format!(
                "frame range end {end} must be greater than start {start}"
            ));
        }
        Ok(FrameRange { start, end })
    }

    /// First frame included in the range.
    pub fn start(&self) -> u32 {
        self.start
    }

    /// First frame after the range; this frame itself is excluded.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// Number of frames in the range.
    pub fn frame_count(&self) -> u32 {
        self.end - self.start
    }

    /// Whether `frame` is inside the half-open range.
    pub fn contains(&self, frame: u32) -> bool {
        self.start <= frame && frame < self.end
    }

    /// Intersect two half-open ranges, returning `None` when they do not overlap.
    pub fn intersection(&self, other: &FrameRange) -> Option<FrameRange> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (end > start).then_some(FrameRange { start, end })
    }

    /// Subtract another range, returning zero, one or two non-empty ranges.
    pub fn subtract(&self, other: &FrameRange) -> Vec<FrameRange> {
        let Some(intersection) = self.intersection(other) else {
            return vec![*self];
        };
        let mut out = Vec::new();
        if self.start < intersection.start {
            out.push(FrameRange {
                start: self.start,
                end: intersection.start,
            });
        }
        if intersection.end < self.end {
            out.push(FrameRange {
                start: intersection.end,
                end: self.end,
            });
        }
        out
    }
}

/// Merge overlapping or adjacent half-open ranges into canonical order.
pub fn normalize_ranges(mut ranges: Vec<FrameRange>) -> Vec<FrameRange> {
    ranges.sort_unstable();
    let mut merged: Vec<FrameRange> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut() {
            if range.start <= last.end {
                last.end = last.end.max(range.end);
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

/// Subtract several invalid ranges from one candidate range.
pub fn subtract_ranges(candidate: FrameRange, invalid: &[FrameRange]) -> Vec<FrameRange> {
    let mut reusable = vec![candidate];
    for span in invalid {
        let mut next = Vec::new();
        for range in reusable {
            next.extend(range.subtract(span));
        }
        reusable = next;
        if reusable.is_empty() {
            break;
        }
    }
    reusable
}

const FNV1A_OFFSET: u64 = 0xcbf29ce484222325;
const FNV1A_PRIME: u64 = 0x100000001b3;
const ASSET_BYTES_DOMAIN: &[u8] = b"flash-cache asset bytes v1";
const ASSET_SET_DOMAIN: &[u8] = b"flash-cache ordered assets v1";

fn fnv1a_update(mut state: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        state ^= u64::from(*byte);
        state = state.wrapping_mul(FNV1A_PRIME);
    }
    state
}

fn fnv1a_len(state: u64, len: usize) -> u64 {
    fnv1a_update(state, &(len as u64).to_le_bytes())
}

fn fnv1a_part(state: u64, bytes: &[u8]) -> u64 {
    fnv1a_update(fnv1a_len(state, bytes.len()), bytes)
}

/// Canonical content fingerprint for one asset's exact bytes.
///
/// This is a deterministic FNV-1a based cache identity, not a cryptographic
/// integrity proof. Renderer/schema version changes remain separate cache-key
/// inputs, so the implementation may be replaced deliberately in a later
/// renderer version without silently reusing old entries.
pub fn asset_bytes_fingerprint(bytes: &[u8]) -> u64 {
    let state = fnv1a_update(FNV1A_OFFSET, ASSET_BYTES_DOMAIN);
    fnv1a_part(state, bytes)
}

/// Canonical fingerprint for a set of named assets.
///
/// Input order does not affect the result; source names are sorted. Names must
/// be non-empty and unique because duplicates cannot both be represented in
/// one canonical cache identity. Path safety remains owned by the image lane;
/// these names are labels for dependency identity only.
pub fn ordered_asset_fingerprint<'a, I>(assets: I) -> Result<u64, String>
where
    I: IntoIterator<Item = (&'a str, &'a [u8])>,
{
    let mut ordered = BTreeMap::new();
    for (source, bytes) in assets {
        if source.is_empty() {
            return Err("asset source must be non-empty".to_string());
        }
        if ordered.insert(source, bytes).is_some() {
            return Err(format!("duplicate asset source {source:?}"));
        }
    }

    let mut state = fnv1a_update(FNV1A_OFFSET, ASSET_SET_DOMAIN);
    state = fnv1a_len(state, ordered.len());
    for (source, bytes) in ordered {
        state = fnv1a_part(state, source.as_bytes());
        state = fnv1a_part(state, bytes);
    }
    Ok(state)
}

fn validate_keyframe_track(keys: &[(u32, f64)], timeline_frames: u32) -> Result<(), String> {
    if timeline_frames == 0 {
        return Err("timeline frames must be greater than zero".to_string());
    }
    if keys.is_empty() {
        return Err("keyframe track must be non-empty".to_string());
    }
    let mut previous_frame = None;
    for (key_frame, value) in keys {
        if *key_frame >= timeline_frames {
            return Err(format!(
                "keyframe frame {key_frame} outside 0..{timeline_frames}"
            ));
        }
        if !value.is_finite() {
            return Err(format!(
                "keyframe value at frame {key_frame} must be finite"
            ));
        }
        if let Some(previous) = previous_frame {
            if *key_frame <= previous {
                return Err(format!(
                    "keyframe frame {key_frame} must be greater than {previous}"
                ));
            }
        }
        previous_frame = Some(*key_frame);
    }
    Ok(())
}

/// Compute the dirty half-open frame span for changing the value at one
/// existing keyframe while all key times remain unchanged.
///
/// Linear keyframe sampling depends on at most the intervals on either side of
/// the edited key. The span therefore starts after the previous key and ends
/// at the next key, excluding both unchanged neighboring endpoints. For the
/// first or last key, clamped tails make the span extend to the timeline edge.
pub fn keyframe_value_edit_span(
    keys: &[(u32, f64)],
    edited_frame: u32,
    timeline_frames: u32,
) -> Result<FrameRange, String> {
    validate_keyframe_track(keys, timeline_frames)?;
    let Some(index) = keys
        .iter()
        .position(|(key_frame, _)| *key_frame == edited_frame)
    else {
        return Err(format!(
            "edited keyframe frame {edited_frame} is not present in the track"
        ));
    };
    let start = if index == 0 { 0 } else { keys[index - 1].0 + 1 };
    let end = if index + 1 == keys.len() {
        timeline_frames
    } else {
        keys[index + 1].0
    };
    FrameRange::new(start, end)
}

/// One ordered node's dependency fingerprint over a half-open frame span.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeDependency {
    id: String,
    fingerprint: u64,
    frames: FrameRange,
}

impl NodeDependency {
    /// Create a node dependency. IDs must be non-empty and unique within a key.
    pub fn new(id: &str, fingerprint: u64, frames: FrameRange) -> Result<NodeDependency, String> {
        if id.is_empty() {
            return Err("node id must be non-empty".to_string());
        }
        Ok(NodeDependency {
            id: id.to_string(),
            fingerprint,
            frames,
        })
    }

    /// Stable node identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Canonical fingerprint of the node's visible content and inputs.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// Half-open frames over which this node can affect output.
    pub fn frames(&self) -> FrameRange {
        self.frames
    }

    /// Clip a precise keyframe-value edit span to the frames this node can
    /// affect. The caller supplies the unchanged keyframe time layout and the
    /// total timeline length. Returns `None` when the edit is outside the
    /// node's active span.
    pub fn keyframe_value_dirty_span(
        &self,
        keys: &[(u32, f64)],
        edited_frame: u32,
        timeline_frames: u32,
    ) -> Result<Option<FrameRange>, String> {
        Ok(
            keyframe_value_edit_span(keys, edited_frame, timeline_frames)?
                .intersection(&self.frames),
        )
    }
}

/// Versioned dependency identity for one cached frame range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CacheKey {
    renderer_version: String,
    schema_version: String,
    settings_fingerprint: u64,
    asset_fingerprint: u64,
    nodes: Vec<NodeDependency>,
    frames: FrameRange,
}

impl CacheKey {
    /// Create a key from canonical renderer, schema, settings, asset and
    /// ordered node fingerprints. Node IDs must be unique.
    pub fn new(
        renderer_version: &str,
        schema_version: &str,
        settings_fingerprint: u64,
        asset_fingerprint: u64,
        nodes: Vec<NodeDependency>,
        frames: FrameRange,
    ) -> Result<CacheKey, String> {
        if renderer_version.is_empty() {
            return Err("renderer_version must be non-empty".to_string());
        }
        if schema_version.is_empty() {
            return Err("schema_version must be non-empty".to_string());
        }
        let mut seen = BTreeSet::new();
        for node in &nodes {
            if !seen.insert(node.id().to_string()) {
                return Err(format!("duplicate node id {:?}", node.id()));
            }
        }
        Ok(CacheKey {
            renderer_version: renderer_version.to_string(),
            schema_version: schema_version.to_string(),
            settings_fingerprint,
            asset_fingerprint,
            nodes,
            frames,
        })
    }

    /// Half-open frame range covered by this cache entry.
    pub fn frames(&self) -> FrameRange {
        self.frames
    }

    /// Ordered node dependencies in painter order.
    pub fn nodes(&self) -> &[NodeDependency] {
        &self.nodes
    }

    /// Renderer implementation version included in this cache identity.
    pub fn renderer_version(&self) -> &str {
        &self.renderer_version
    }

    /// Scene/cache schema version included in this cache identity.
    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    /// Canonical fingerprint of renderer settings.
    pub fn settings_fingerprint(&self) -> u64 {
        self.settings_fingerprint
    }

    /// Canonical fingerprint of all asset byte dependencies.
    pub fn asset_fingerprint(&self) -> u64 {
        self.asset_fingerprint
    }

    /// Compute frame spans that cannot be reused when moving from this key to
    /// an updated key. Spans outside this key's cached range are clipped away.
    pub fn invalidation_spans(&self, updated: &CacheKey) -> Vec<FrameRange> {
        let full = vec![self.frames];
        if self.renderer_version != updated.renderer_version
            || self.schema_version != updated.schema_version
            || self.settings_fingerprint != updated.settings_fingerprint
            || self.asset_fingerprint != updated.asset_fingerprint
        {
            return full;
        }

        let before_ids: Vec<&str> = self.nodes.iter().map(NodeDependency::id).collect();
        let after_ids: Vec<&str> = updated.nodes.iter().map(NodeDependency::id).collect();
        let before_set: BTreeSet<&str> = before_ids.iter().copied().collect();
        let after_set: BTreeSet<&str> = after_ids.iter().copied().collect();

        let mut invalid = Vec::new();
        if before_ids == after_ids {
            for (before, after) in self.nodes.iter().zip(&updated.nodes) {
                if before.fingerprint != after.fingerprint {
                    invalid.push(before.frames);
                }
                if before.frames != after.frames {
                    invalid.push(before.frames);
                    invalid.push(after.frames);
                }
            }
        } else if before_set == after_set {
            // Reordered blended nodes can change composition wherever they overlap.
            return full;
        } else {
            for id in before_set.union(&after_set) {
                let before = self.nodes.iter().find(|node| node.id() == *id);
                let after = updated.nodes.iter().find(|node| node.id() == *id);
                match (before, after) {
                    (Some(before), Some(after)) => {
                        if before.fingerprint != after.fingerprint {
                            invalid.push(before.frames);
                        }
                        if before.frames != after.frames {
                            invalid.push(before.frames);
                            invalid.push(after.frames);
                        }
                    }
                    (Some(removed), None) => invalid.push(removed.frames),
                    (None, Some(added)) => invalid.push(added.frames),
                    (None, None) => unreachable!("union member missing from both keys"),
                }
            }
        }

        normalize_ranges(invalid)
            .iter()
            .filter_map(|span| self.frames.intersection(span))
            .collect()
    }

    /// Compute non-empty frame spans from this key that remain reusable under
    /// an updated dependency key.
    pub fn reusable_ranges(&self, updated: &CacheKey) -> Vec<FrameRange> {
        subtract_ranges(self.frames, &self.invalidation_spans(updated))
    }
}
