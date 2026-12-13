//! The cast: up to [`MAX_CAST`] people picked by clicking, in priority order. Each member keeps
//! its own track binding and appearance signature, so it is re-identified independently after
//! an occlusion or a scene cut, and an *activity score* computed from the picture alone (motion
//! inside the person's box, movement across the stage, stepping forward, stage light). The
//! subject selector follows the active member (see [`crate::subject::LockMode::Cast`]) and
//! switches between members by cue or by its switching policy.
//!
//! Saved casts start as *placeholders*: named slots with nobody bound yet. Adding a person
//! (shift-click) fills the first placeholder before appending.

use std::collections::HashSet;
use std::time::Duration;

use serde::Serialize;

use crate::color::AppearanceSignature;
use crate::detect::BBox;
use crate::frame::Frame;
use crate::geometry::PixelRect;

/// Most people a cast holds (one per number key).
pub const MAX_CAST: usize = 6;
/// Longest member label kept.
pub const MAX_LABEL: usize = 24;
/// Weight of a new sighting when a visible member's signature adapts to lighting changes.
const SIGNATURE_ADAPTATION: f32 = 0.05;
/// Luminance samples per person box (columns × rows) for the motion measure.
const GRID_W: u32 = 12;
const GRID_H: u32 = 16;
/// Time constant of the activity score's smoothing.
const ACTIVITY_TAU: f64 = 0.6;

/// A visible, confirmed track inside the Red Zone, as the cast sees it.
#[derive(Debug, Clone, Copy)]
pub struct CastView {
    pub id: u64,
    pub bbox: BBox,
    pub first_seen: Duration,
    pub score: f32,
    /// Track velocity in pixels per second.
    pub velocity: (f64, f64),
}

#[derive(Debug, Clone)]
struct CastMember {
    label: String,
    track: Option<u64>,
    signature: Option<AppearanceSignature>,
    last_seen: Option<Duration>,
    visible: bool,
    activity: f32,
    motion: Option<MotionSample>,
}

impl CastMember {
    fn placeholder(label: String) -> Self {
        Self {
            label,
            track: None,
            signature: None,
            last_seen: None,
            visible: false,
            activity: 0.0,
            motion: None,
        }
    }

    fn is_placeholder(&self) -> bool {
        self.track.is_none() && self.signature.is_none()
    }

    fn bind(&mut self, track: u64, signature: Option<AppearanceSignature>, pts: Duration) {
        self.track = Some(track);
        self.signature = signature;
        self.last_seen = Some(pts);
        self.visible = true;
        self.activity = 0.0;
        self.motion = None;
    }
}

/// The previous look at a member, for frame-to-frame activity.
#[derive(Debug, Clone)]
struct MotionSample {
    grid: Vec<u8>,
    height: f32,
    pts: Duration,
}

/// One member for the UI (`slot` counts from 1, in priority order).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMemberState {
    pub slot: u8,
    pub label: String,
    pub track_id: Option<u64>,
    pub visible: bool,
    pub active: bool,
    /// A saved slot nobody has been placed in yet.
    pub placeholder: bool,
    /// Smoothed activity score (about `0.0..=1.0`; a still person scores near zero).
    pub activity: f32,
}

/// Re-identification limits, from the subject settings.
#[derive(Debug, Clone, Copy)]
pub struct Reid {
    pub window: Duration,
    pub min_similarity: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Cast {
    members: Vec<CastMember>,
    active: Option<usize>,
}

impl Cast {
    /// A cast of named placeholders (a saved cast at the start of a session).
    pub fn from_labels(labels: &[String]) -> Self {
        Self {
            members: labels
                .iter()
                .filter_map(|l| clean_label(l))
                .take(MAX_CAST)
                .map(CastMember::placeholder)
                .collect(),
            active: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether any member has been placed on a person this session.
    pub fn has_people(&self) -> bool {
        self.members.iter().any(|m| !m.is_placeholder())
    }

    /// Index of the active member, if one is being followed.
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    /// Index of the member bound to `track`.
    pub fn index_of(&self, track: u64) -> Option<usize> {
        self.members.iter().position(|m| m.track == Some(track))
    }

    /// Track of member `index` when it is visible this frame.
    pub fn visible_track(&self, index: usize) -> Option<u64> {
        self.members
            .get(index)
            .filter(|m| m.visible)
            .and_then(|m| m.track)
    }

    pub fn is_visible(&self, index: usize) -> bool {
        self.members.get(index).is_some_and(|m| m.visible)
    }

    /// When member `index` was last seen.
    pub fn last_seen(&self, index: usize) -> Option<Duration> {
        self.members.get(index).and_then(|m| m.last_seen)
    }

    pub fn activity(&self, index: usize) -> f32 {
        self.members.get(index).map_or(0.0, |m| m.activity)
    }

    /// The highest-priority visible member.
    pub fn first_visible(&self) -> Option<usize> {
        self.members.iter().position(|m| m.visible)
    }

    /// Visible member indexes in priority order.
    pub fn visible_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.visible)
            .map(|(i, _)| i)
    }

    pub fn set_active(&mut self, index: Option<usize>) {
        self.active = index.filter(|&i| i < self.members.len());
    }

    /// Places the person `view` in the first placeholder, else adds them at the end.
    pub fn add(&mut self, frame: &Frame, view: &CastView, pts: Duration) -> Result<usize, String> {
        let signature =
            AppearanceSignature::from_person(frame, view.bbox.to_pixel_rect(frame.size()));
        self.place(view.id, signature, pts)
    }

    /// Like [`Cast::add`], with a signature captured earlier (the single follow lock).
    pub fn place(
        &mut self,
        track: u64,
        signature: Option<AppearanceSignature>,
        pts: Duration,
    ) -> Result<usize, String> {
        if let Some(index) = self.index_of(track) {
            return Err(format!(
                "{} is already in the cast",
                self.members[index].label
            ));
        }
        if let Some(index) = self.members.iter().position(CastMember::is_placeholder) {
            self.members[index].bind(track, signature, pts);
            return Ok(index);
        }
        if self.members.len() >= MAX_CAST {
            return Err(format!("The cast is full ({MAX_CAST} people)"));
        }
        let mut member = CastMember::placeholder(format!("Person {}", self.members.len() + 1));
        member.bind(track, signature, pts);
        self.members.push(member);
        Ok(self.members.len() - 1)
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.members.len() {
            return false;
        }
        self.members.remove(index);
        self.active = match self.active {
            Some(a) if a == index => None,
            Some(a) if a > index => Some(a - 1),
            other => other,
        };
        true
    }

    pub fn rename(&mut self, index: usize, label: &str) -> bool {
        match (self.members.get_mut(index), clean_label(label)) {
            (Some(member), Some(label)) => {
                member.label = label;
                true
            }
            _ => false,
        }
    }

    /// Moves member `from` to position `to` (priority order); the active member stays active.
    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from >= self.members.len() || to >= self.members.len() {
            return false;
        }
        let member = self.members.remove(from);
        self.members.insert(to, member);
        self.active = self.active.map(|a| {
            if a == from {
                to
            } else if from < a && a <= to {
                a - 1
            } else if to <= a && a < from {
                a + 1
            } else {
                a
            }
        });
        true
    }

    pub fn clear(&mut self) {
        self.members.clear();
        self.active = None;
    }

    /// Member labels in priority order (what a profile saves).
    pub fn labels(&self) -> Vec<String> {
        self.members.iter().map(|m| m.label.clone()).collect()
    }

    /// Updates every member's binding and activity for one analysed frame. A member whose track
    /// vanished is re-identified by appearance among tracks that appeared after it was lost (or
    /// among all tracks right after a scene cut), never stealing a track another member holds.
    /// `zone_luma` is the Red Zone's mean brightness (`0..=255`), for the stage-light measure.
    pub fn refresh(
        &mut self,
        frame: &Frame,
        visible: &[CastView],
        reid: Reid,
        after_cut: bool,
        zone_luma: f32,
        pts: Duration,
    ) {
        let mut claimed: HashSet<u64> = HashSet::new();
        for member in &mut self.members {
            member.visible = false;
            if let Some(view) = member
                .track
                .and_then(|id| visible.iter().find(|v| v.id == id))
            {
                member.visible = true;
                member.last_seen = Some(pts);
                claimed.insert(view.id);
                if view.score >= 0.5
                    && let Some(signature) = &mut member.signature
                    && let Some(seen) = AppearanceSignature::from_person(
                        frame,
                        view.bbox.to_pixel_rect(frame.size()),
                    )
                {
                    signature.blend(&seen, SIGNATURE_ADAPTATION);
                }
            }
        }
        for member in &mut self.members {
            let Some(last_seen) = member.last_seen else {
                continue;
            };
            if member.visible || pts.saturating_sub(last_seen) > reid.window {
                continue;
            }
            let Some(signature) = &member.signature else {
                continue;
            };
            let best = visible
                .iter()
                .filter(|v| !claimed.contains(&v.id))
                .filter(|v| after_cut || v.first_seen + Duration::from_millis(100) >= last_seen)
                .filter_map(|v| {
                    let seen = AppearanceSignature::from_person(
                        frame,
                        v.bbox.to_pixel_rect(frame.size()),
                    )?;
                    Some((v, signature.similarity(&seen)))
                })
                .filter(|(_, similarity)| *similarity >= reid.min_similarity)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((view, similarity)) = best {
                tracing::debug!(
                    label = %member.label,
                    track = view.id,
                    similarity,
                    "re-identified cast member"
                );
                member.track = Some(view.id);
                member.visible = true;
                member.last_seen = Some(pts);
                member.motion = None;
                claimed.insert(view.id);
            }
        }
        for member in &mut self.members {
            let view = member
                .track
                .filter(|_| member.visible)
                .and_then(|id| visible.iter().find(|v| v.id == id));
            update_activity(member, frame, view, zone_luma, pts);
        }
    }

    /// Snapshot for the UI.
    pub fn states(&self) -> Vec<CastMemberState> {
        self.members
            .iter()
            .enumerate()
            .map(|(i, m)| CastMemberState {
                slot: u8::try_from(i + 1).unwrap_or(u8::MAX),
                label: m.label.clone(),
                track_id: m.track,
                visible: m.visible,
                active: self.active == Some(i),
                placeholder: m.is_placeholder(),
                activity: m.activity,
            })
            .collect()
    }
}

fn clean_label(label: &str) -> Option<String> {
    let label: String = label.trim().chars().take(MAX_LABEL).collect();
    (!label.is_empty()).then_some(label)
}

/// Advances a member's smoothed activity score. The raw score adds up:
/// * motion inside the box (mean absolute luminance change of a coarse grid, so a strumming
///   arm or a drummer counts even when the box stays put),
/// * movement across the stage (speed in body heights per second),
/// * stepping forward (the box growing),
///
/// and is then scaled by the stage light on the person relative to the zone (a spotlit soloist
/// scores up to 1.6×, a person in shadow down to 0.6×).
fn update_activity(
    member: &mut CastMember,
    frame: &Frame,
    view: Option<&CastView>,
    zone_luma: f32,
    pts: Duration,
) {
    let previous_pts = member.motion.as_ref().map(|m| m.pts);
    let dt = previous_pts.map_or(0.0, |p| pts.saturating_sub(p).as_secs_f64());
    let Some(view) = view else {
        // Off stage: the score fades out.
        if dt > 0.0 {
            member.activity *= (-dt / ACTIVITY_TAU).exp() as f32;
        }
        member.motion = member.motion.take().map(|m| MotionSample { pts, ..m });
        return;
    };
    let rect = view.bbox.to_pixel_rect(frame.size());
    let Some(grid) = luma_grid(frame, rect) else {
        return;
    };
    let height = view.bbox.height().max(1.0);
    let luma = grid.iter().map(|&v| f32::from(v)).sum::<f32>() / grid.len().max(1) as f32;
    if let Some(previous) = &member.motion
        && dt > 0.0
        && previous.grid.len() == grid.len()
    {
        let motion = grid
            .iter()
            .zip(&previous.grid)
            .map(|(a, b)| f32::from(a.abs_diff(*b)))
            .sum::<f32>()
            / (grid.len() as f32 * 255.0);
        let speed = (view.velocity.0.hypot(view.velocity.1) / f64::from(height)) as f32;
        let growth = ((height - previous.height) / previous.height.max(1.0)) as f64 / dt;
        let light = if zone_luma > 1.0 {
            (luma / zone_luma).clamp(0.6, 1.6)
        } else {
            1.0
        };
        let raw = (motion * 4.0 + speed * 0.3 + (growth.max(0.0) as f32) * 0.5) * light;
        let alpha = 1.0 - (-dt / ACTIVITY_TAU).exp() as f32;
        member.activity += (raw.clamp(0.0, 2.0) - member.activity) * alpha;
    }
    member.motion = Some(MotionSample { grid, height, pts });
}

/// Mean luminance of the Red Zone (sparse samples), `0..=255`.
pub fn mean_luma(frame: &Frame, rect: PixelRect) -> f32 {
    luma_grid(frame, rect).map_or(0.0, |g| {
        g.iter().map(|&v| f32::from(v)).sum::<f32>() / g.len().max(1) as f32
    })
}

/// A `GRID_W × GRID_H` luminance sample of `rect`.
fn luma_grid(frame: &Frame, rect: PixelRect) -> Option<Vec<u8>> {
    if rect.width < GRID_W || rect.height < GRID_H {
        return None;
    }
    let mut grid = Vec::with_capacity((GRID_W * GRID_H) as usize);
    for gy in 0..GRID_H {
        let y = rect.y + (2 * gy + 1) * rect.height / (2 * GRID_H);
        for gx in 0..GRID_W {
            let x = rect.x + (2 * gx + 1) * rect.width / (2 * GRID_W);
            let [r, g, b] = frame.rgb_at(x, y)?;
            let luma = (u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8;
            grid.push(u8::try_from(luma).unwrap_or(u8::MAX));
        }
    }
    Some(grid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{PixelFormat, frame_len};

    const W: u32 = 320;
    const H: u32 = 240;

    fn frame(fill: impl Fn(u32, u32) -> u8, pts_ms: u64) -> Frame {
        let mut data = vec![0u8; frame_len(W, H, PixelFormat::Rgb8)];
        for y in 0..H {
            for x in 0..W {
                let v = fill(x, y);
                let i = ((y * W + x) * 3) as usize;
                data[i..i + 3].copy_from_slice(&[v, v, v]);
            }
        }
        Frame::new(W, H, PixelFormat::Rgb8, data, Duration::from_millis(pts_ms)).unwrap()
    }

    fn view(id: u64, x: f32) -> CastView {
        CastView {
            id,
            bbox: BBox::new(x, 40.0, x + 60.0, 200.0),
            first_seen: Duration::ZERO,
            score: 0.9,
            velocity: (0.0, 0.0),
        }
    }

    #[test]
    fn a_moving_person_scores_higher_than_a_still_one() {
        let mut cast = Cast::default();
        let first = frame(|_, _| 100, 0);
        cast.add(&first, &view(1, 20.0), Duration::ZERO).unwrap();
        cast.add(&first, &view(2, 200.0), Duration::ZERO).unwrap();
        let reid = Reid {
            window: Duration::from_secs(5),
            min_similarity: 0.6,
        };
        for step in 1..30u64 {
            // The left person flickers (arms moving); the right one stands still.
            let f = frame(
                |x, y| {
                    if x < 80 && (x / 6 + y / 6 + step as u32).is_multiple_of(2) {
                        200
                    } else {
                        100
                    }
                },
                step * 40,
            );
            cast.refresh(
                &f,
                &[view(1, 20.0), view(2, 200.0)],
                reid,
                false,
                100.0,
                f.pts(),
            );
        }
        assert!(cast.activity(0) > 0.3, "mover {}", cast.activity(0));
        assert!(cast.activity(1) < 0.02, "still {}", cast.activity(1));
    }

    #[test]
    fn saved_labels_become_placeholders_filled_in_order() {
        let mut cast = Cast::from_labels(&[
            String::from("Pastor"),
            String::from("  "),
            String::from("Drums"),
        ]);
        assert_eq!(cast.len(), 2);
        assert!(!cast.has_people());
        let f = frame(|_, _| 90, 0);
        assert_eq!(cast.add(&f, &view(7, 20.0), Duration::ZERO), Ok(0));
        assert_eq!(cast.add(&f, &view(8, 200.0), Duration::ZERO), Ok(1));
        assert_eq!(cast.add(&f, &view(9, 120.0), Duration::ZERO), Ok(2));
        let states = cast.states();
        assert_eq!(states[0].label, "Pastor");
        assert_eq!(states[1].label, "Drums");
        assert_eq!(states[2].label, "Person 3");
        assert!(states.iter().all(|s| !s.placeholder));
    }

    #[test]
    fn reorder_keeps_the_active_member() {
        let mut cast = Cast::from_labels(&["A", "B", "C", "D"].map(String::from));
        cast.set_active(Some(1));
        cast.reorder(3, 0);
        assert_eq!(cast.active(), Some(2));
        cast.reorder(2, 3);
        assert_eq!(cast.active(), Some(3));
        assert_eq!(cast.labels(), ["D", "A", "C", "B"]);
    }
}
