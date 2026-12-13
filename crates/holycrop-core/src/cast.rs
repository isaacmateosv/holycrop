//! The cast: up to [`MAX_CAST`] people picked by clicking, in priority order. Each member keeps
//! its own track binding and appearance signature, so it is re-identified independently after
//! an occlusion or a scene cut. The subject selector follows the active member (see
//! [`crate::subject::LockMode::Cast`]); cues switch the active member.

use std::collections::HashSet;
use std::time::Duration;

use serde::Serialize;

use crate::color::AppearanceSignature;
use crate::detect::BBox;
use crate::frame::Frame;

/// Most people a cast holds (one per number key).
pub const MAX_CAST: usize = 6;
/// Longest member label kept.
const MAX_LABEL: usize = 24;
/// Weight of a new sighting when a visible member's signature adapts to lighting changes.
const SIGNATURE_ADAPTATION: f32 = 0.05;

/// A visible, confirmed track inside the Red Zone, as the cast sees it.
#[derive(Debug, Clone, Copy)]
pub struct CastView {
    pub id: u64,
    pub bbox: BBox,
    pub first_seen: Duration,
    pub score: f32,
}

#[derive(Debug, Clone)]
struct CastMember {
    label: String,
    track: Option<u64>,
    signature: Option<AppearanceSignature>,
    last_seen: Duration,
    visible: bool,
}

/// One member for the UI (`slot` counts from 1, in priority order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMemberState {
    pub slot: u8,
    pub label: String,
    pub track_id: Option<u64>,
    pub visible: bool,
    pub active: bool,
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
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn len(&self) -> usize {
        self.members.len()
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

    /// The highest-priority visible member.
    pub fn first_visible(&self) -> Option<usize> {
        self.members.iter().position(|m| m.visible)
    }

    pub fn set_active(&mut self, index: Option<usize>) {
        self.active = index.filter(|&i| i < self.members.len());
    }

    /// Adds the person `view` at the end; returns its index.
    pub fn add(&mut self, frame: &Frame, view: &CastView, pts: Duration) -> Result<usize, String> {
        if let Some(index) = self.index_of(view.id) {
            return Err(format!("{} is already in the cast", self.label(index)));
        }
        if self.members.len() >= MAX_CAST {
            return Err(format!("The cast is full ({MAX_CAST} people)"));
        }
        self.members.push(CastMember {
            label: format!("Person {}", self.members.len() + 1),
            track: Some(view.id),
            signature: AppearanceSignature::from_person(
                frame,
                view.bbox.to_pixel_rect(frame.size()),
            ),
            last_seen: pts,
            visible: true,
        });
        Ok(self.members.len() - 1)
    }

    /// Adds a person with a signature captured earlier (the single follow lock).
    pub fn add_known(
        &mut self,
        track: u64,
        signature: Option<AppearanceSignature>,
        pts: Duration,
    ) -> Option<usize> {
        if self.index_of(track).is_some() || self.members.len() >= MAX_CAST {
            return None;
        }
        self.members.push(CastMember {
            label: format!("Person {}", self.members.len() + 1),
            track: Some(track),
            signature,
            last_seen: pts,
            visible: true,
        });
        Some(self.members.len() - 1)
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
        let label: String = label.trim().chars().take(MAX_LABEL).collect();
        match self.members.get_mut(index) {
            Some(member) if !label.is_empty() => {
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
        let active = self.active.map(|a| self.members[a].track);
        let member = self.members.remove(from);
        self.members.insert(to, member);
        if let Some(track) = active {
            self.active = self.members.iter().position(|m| m.track == track);
        }
        true
    }

    pub fn clear(&mut self) {
        self.members.clear();
        self.active = None;
    }

    fn label(&self, index: usize) -> &str {
        self.members.get(index).map_or("", |m| m.label.as_str())
    }

    /// Updates every member's binding for one analysed frame. A member whose track vanished is
    /// re-identified by appearance among tracks that appeared after it was lost (or among all
    /// tracks right after a scene cut), never stealing a track another member holds.
    pub fn refresh(
        &mut self,
        frame: &Frame,
        visible: &[CastView],
        reid: Reid,
        after_cut: bool,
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
                member.last_seen = pts;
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
            if member.visible || pts.saturating_sub(member.last_seen) > reid.window {
                continue;
            }
            let Some(signature) = &member.signature else {
                continue;
            };
            let best = visible
                .iter()
                .filter(|v| !claimed.contains(&v.id))
                .filter(|v| {
                    after_cut || v.first_seen + Duration::from_millis(100) >= member.last_seen
                })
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
                member.last_seen = pts;
                claimed.insert(view.id);
            }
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
            })
            .collect()
    }
}
