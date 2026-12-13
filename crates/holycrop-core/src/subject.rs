//! Subject selection: decides *who* the Green viewport follows, and what it does when nobody
//! is there.
//!
//! * **Auto** — the primary person in the Red Zone (largest / most confident / most central),
//!   with hysteresis so two similar people do not make the shot flap between them.
//! * **Click-to-lock** — follows one track id; if that id disappears (occlusion, exit and
//!   re-entry, scene cut) the person is re-identified by an upper/lower-body colour signature.
//! * **Outfit colour** — follows whoever wears the eyedropper-picked colour (e.g. one of two
//!   guitarists); repeatable across batch jobs because it does not depend on track ids.
//! * **Fallback** — hold the last framing for a while, then hold, glide to the zone centre,
//!   switch to the next subject or glide to a custom home anchor (the podium).

use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cast::{Cast, CastMemberState, CastView, MAX_CAST, MAX_LABEL, Reid, mean_luma};
use crate::color::{AppearanceSignature, HsvRange, color_ratio, sample_hsv, torso_region};
use crate::detect::BBox;
use crate::frame::Frame;
use crate::geometry::{NormPoint, PointF, ViewportGeometry};
use crate::gimbal::AimPoint;
use crate::track::Track;

/// Minimum colour coverage used when a colour is picked with the eyedropper.
pub const DEFAULT_MIN_COLOR_RATIO: f32 = 0.12;
/// Share of a new observation blended into a locked subject's appearance signature.
const SIGNATURE_ADAPTATION: f32 = 0.05;
/// Snap window after a scene cut during which re-acquiring the subject jumps instead of panning.
const CUT_SNAP_WINDOW: Duration = Duration::from_millis(800);

/// How automatic mode ranks the people inside the Red Zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum AutoStrategy {
    Largest,
    HighestConfidence,
    ClosestToCenter,
    /// Weighted mix of size, centrality and confidence.
    #[default]
    Balanced,
}

/// Outfit-colour lock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColorLock {
    pub range: HsvRange,
    /// Minimum fraction of the torso that must match the range (`0.0..=1.0`).
    pub min_ratio: f32,
}

/// What to do once the hold time after losing the subject has elapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FallbackAction {
    /// Keep the last framing indefinitely.
    HoldPosition,
    /// Glide slowly back to the centre of the Red Zone.
    #[default]
    ReturnToCenter,
    /// Follow the next active person in the Red Zone.
    SwitchToNextSubject,
    /// Glide to the custom home anchor (e.g. the podium).
    HomeAnchor,
}

/// Out-of-frame behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct FallbackSettings {
    /// How long the last framing is held after the subject disappears.
    pub hold_ms: u32,
    pub action: FallbackAction,
    /// Home anchor in normalized canvas coordinates (used by `HomeAnchor`).
    pub home: Option<NormPoint>,
}

impl Default for FallbackSettings {
    fn default() -> Self {
        Self {
            hold_ms: 2000,
            action: FallbackAction::ReturnToCenter,
            home: None,
        }
    }
}

/// How the cast switches between its members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SwitchPolicy {
    /// Only cues (number keys, chips, clicks) change who is followed.
    #[default]
    Director,
    /// Follow the highest-priority member on stage; when they leave, the next one.
    Priority,
    /// Follow member 1 unless another member is clearly more active (a solo, a speaker
    /// gesturing, a spotlight); return to member 1 once things calm down.
    Activity,
}

/// Cast behaviour (persisted in profiles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct CastSettings {
    pub policy: SwitchPolicy,
    /// Saved member names in priority order; they start each session as empty slots that
    /// shift-clicks fill.
    pub members: Vec<String>,
    /// Activity policy: a member must be this many times more active than the one on screen…
    pub activity_margin: f32,
    /// …for this long to take over.
    pub activity_dwell_ms: u32,
    /// Activity policy: return to member 1 after this long without a clearly more active
    /// member.
    pub return_after_ms: u32,
    /// A manual cue pauses automatic switching for this long.
    pub manual_hold_ms: u32,
    /// Switching to someone further away than this fraction of the Red Zone width cuts
    /// instead of panning (`1.0` always pans).
    pub cut_distance: f32,
    /// Frame two members together when both fit in the vertical crop.
    pub two_shot: bool,
}

impl Default for CastSettings {
    fn default() -> Self {
        Self {
            policy: SwitchPolicy::Director,
            members: Vec::new(),
            activity_margin: 2.0,
            activity_dwell_ms: 1500,
            return_after_ms: 4000,
            manual_hold_ms: 8000,
            cut_distance: 0.6,
            two_shot: true,
        }
    }
}

impl CastSettings {
    /// Copy with tunables clamped into their supported ranges.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        self.members = self
            .members
            .iter()
            .map(|m| m.trim().chars().take(MAX_LABEL).collect::<String>())
            .filter(|m| !m.is_empty())
            .take(MAX_CAST)
            .collect();
        self.activity_margin = finite(self.activity_margin, 2.0).clamp(1.1, 10.0);
        self.activity_dwell_ms = self.activity_dwell_ms.clamp(200, 20_000);
        self.return_after_ms = self.return_after_ms.clamp(500, 60_000);
        self.manual_hold_ms = self.manual_hold_ms.min(120_000);
        self.cut_distance = finite(self.cut_distance, 0.6).clamp(0.1, 1.0);
        self
    }
}

/// Below this activity a member counts as still (noise floor of the motion measure).
const ACTIVITY_FLOOR: f32 = 0.03;
/// Two-shot: both people must fit in this share of the crop width.
const TWO_SHOT_FILL: f32 = 0.85;

/// Subject-lock settings (persisted in profiles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct SubjectSettings {
    pub auto_strategy: AutoStrategy,
    /// When set, sessions start in outfit-colour lock mode (useful for batch jobs).
    pub color_lock: Option<ColorLock>,
    /// How long a click-locked subject is searched for by appearance after disappearing.
    pub reid_window_ms: u32,
    /// Minimum appearance similarity (`0.0..=1.0`) to re-acquire a locked subject.
    pub reid_min_similarity: f32,
    /// A challenger must score this many times higher to take over an automatic/colour lock…
    pub switch_margin: f32,
    /// …continuously for this long.
    pub switch_dwell_ms: u32,
    pub fallback: FallbackSettings,
    pub cast: CastSettings,
}

impl Default for SubjectSettings {
    fn default() -> Self {
        Self {
            auto_strategy: AutoStrategy::Balanced,
            color_lock: None,
            reid_window_ms: 5000,
            reid_min_similarity: 0.6,
            switch_margin: 1.35,
            switch_dwell_ms: 600,
            fallback: FallbackSettings::default(),
            cast: CastSettings::default(),
        }
    }
}

/// Runtime lock mode. Track locks are never persisted: track ids only live for one session.
#[derive(Debug, Clone, PartialEq)]
pub enum LockMode {
    Auto,
    Color(ColorLock),
    Track {
        id: u64,
        signature: Option<Box<AppearanceSignature>>,
    },
    /// Following the cast's active member.
    Cast,
}

/// Commands from the UI or the CLI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LockCommand {
    /// Follow the automatic primary subject.
    Auto,
    /// Lock onto the person under a canvas point ("Click Person to Lock").
    LockAt { point: NormPoint },
    /// Lock onto a specific track id.
    LockTrack { id: u64 },
    /// Sample the outfit colour under a point and lock onto it ("Pick Outfit Color").
    PickColorAt { point: NormPoint },
    /// Lock onto an explicit colour range.
    LockColor { lock: ColorLock },
    /// Set or clear the home anchor.
    SetHome { point: Option<NormPoint> },
    /// Release any lock and glide back to the Red Zone centre ("Reset to Center").
    Recenter,
    /// Add the person with this track id to the cast (shift-click).
    CastAdd { id: u64 },
    /// Remove cast member `slot` (counting from 1).
    CastRemove { slot: u8 },
    /// Follow cast member `slot` (number keys, chip clicks).
    CastCue { slot: u8 },
    /// Rename cast member `slot`.
    CastRename { slot: u8, label: String },
    /// Move cast member `slot` to position `to` (priority order).
    CastMove { slot: u8, to: u8 },
    /// Empty the cast.
    CastClear,
}

/// Lock state shown by the status LEDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LockStatus {
    /// No subject seen yet.
    Idle,
    /// Following a subject.
    Locked,
    /// Subject lost; holding the last framing.
    Searching,
    /// Fallback action in progress.
    Fallback,
}

impl LockStatus {
    /// Short lowercase label (same as the serialized form).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Locked => "locked",
            Self::Searching => "searching",
            Self::Fallback => "fallback",
        }
    }
}

/// Outcome of one selection step.
#[derive(Debug, Clone, PartialEq)]
pub struct SubjectDecision {
    pub aim: AimPoint,
    pub status: LockStatus,
    pub target_id: Option<u64>,
    pub confidence: f32,
    /// Jump instead of panning (subject found again right after a scene cut).
    pub snap: bool,
    /// Feedback for the latest command, e.g. "No person at that point".
    pub notice: Option<String>,
}

struct Candidate<'a> {
    track: &'a Track,
    bbox: BBox,
}

/// Stateful subject selector, driven once per analysed frame.
pub struct SubjectSelector {
    settings: SubjectSettings,
    mode: LockMode,
    current: Option<u64>,
    challenger: Option<(u64, Duration)>,
    last_target_aim: Option<AimPoint>,
    last_seen: Option<Duration>,
    lost_since: Option<Duration>,
    cut_snap_until: Option<Duration>,
    recenter_until: Option<Duration>,
    pending: Vec<LockCommand>,
    ever_locked: bool,
    cast: Cast,
    /// Automatic cast switching is paused until then (after a manual cue).
    manual_until: Option<Duration>,
    /// A member about to take over by policy, and since when.
    policy_challenger: Option<(usize, Duration)>,
    /// Since when the active member has been no more active than member 1.
    calm_since: Option<Duration>,
    /// Aim x before a cast switch, to decide between a cut and a pan.
    switch_from: Option<f64>,
    /// Pan distance (pixels) beyond which a cast switch cuts.
    cut_px: f64,
}

impl std::fmt::Debug for SubjectSelector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubjectSelector")
            .field("mode", &self.mode)
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

impl SubjectSelector {
    pub fn new(settings: SubjectSettings) -> Self {
        let mode = settings.color_lock.map_or(LockMode::Auto, LockMode::Color);
        let cast = Cast::from_labels(&settings.cast.members);
        Self {
            settings,
            mode,
            current: None,
            challenger: None,
            last_target_aim: None,
            last_seen: None,
            lost_since: None,
            cut_snap_until: None,
            recenter_until: None,
            pending: Vec::new(),
            ever_locked: false,
            cast,
            manual_until: None,
            policy_challenger: None,
            calm_since: None,
            switch_from: None,
            cut_px: f64::INFINITY,
        }
    }

    pub fn settings(&self) -> &SubjectSettings {
        &self.settings
    }

    /// Applies new settings; an explicit colour lock in the settings switches to colour mode.
    pub fn set_settings(&mut self, settings: SubjectSettings) {
        if let Some(lock) = settings.color_lock
            && !matches!(self.mode, LockMode::Track { .. } | LockMode::Cast)
        {
            self.mode = LockMode::Color(lock);
        }
        if !self.cast.has_people() && settings.cast.members != self.cast.labels() {
            self.cast = Cast::from_labels(&settings.cast.members);
            if matches!(self.mode, LockMode::Cast) {
                self.mode = LockMode::Auto;
            }
        }
        self.settings = settings;
    }

    pub fn mode(&self) -> &LockMode {
        &self.mode
    }

    /// The cast for the UI, in priority order.
    pub fn cast_states(&self) -> Vec<CastMemberState> {
        self.cast.states()
    }

    /// Cast slot (from 1) of the member bound to `track`.
    pub fn cast_slot(&self, track: u64) -> Option<u8> {
        self.cast
            .index_of(track)
            .and_then(|i| u8::try_from(i + 1).ok())
    }

    fn reid(&self) -> Reid {
        Reid {
            window: Duration::from_millis(u64::from(self.settings.reid_window_ms)),
            min_similarity: self.settings.reid_min_similarity,
        }
    }

    /// Queues a command; it is applied with the next analysed frame.
    pub fn push(&mut self, command: LockCommand) {
        self.pending.push(command);
    }

    /// Notifies a hard cut: track ids are not comparable across it, so the next acquisition
    /// snaps and click-locks re-identify by appearance.
    pub fn scene_cut(&mut self, pts: Duration) {
        self.current = match self.mode {
            LockMode::Track { .. } | LockMode::Cast => self.current,
            _ => None,
        };
        self.challenger = None;
        self.cut_snap_until = Some(pts + CUT_SNAP_WINDOW);
    }

    /// Selects the subject for one analysed frame.
    pub fn update(
        &mut self,
        frame: &Frame,
        tracks: &[Track],
        geometry: &ViewportGeometry,
    ) -> SubjectDecision {
        let pts = frame.pts();
        let visible: Vec<Candidate<'_>> = tracks
            .iter()
            .filter(|t| t.is_tracked())
            .map(|track| Candidate {
                track,
                bbox: track.bbox(),
            })
            .filter(|c| {
                let (cx, cy) = c.bbox.center();
                geometry.zone_contains(f64::from(cx), f64::from(cy))
            })
            .collect();

        self.cut_px = f64::from(self.settings.cast.cut_distance) * f64::from(geometry.red.width);
        if self.cast.has_people() {
            let views = cast_views(&visible);
            let reid = self.reid();
            let after_cut = self.cut_snap_until.is_some();
            let zone_luma = mean_luma(frame, geometry.red);
            self.cast
                .refresh(frame, &views, reid, after_cut, zone_luma, pts);
        }
        let notice = self.apply_commands(frame, &visible, geometry);
        if matches!(self.mode, LockMode::Cast) {
            self.apply_policy(pts);
        }
        let chosen = match self.mode.clone() {
            LockMode::Cast => self.follow_cast(&visible),
            LockMode::Track { id, signature } => {
                self.follow_locked(frame, &visible, id, signature, pts)
            }
            LockMode::Color(lock) => self.follow_color(frame, &visible, &lock, pts),
            LockMode::Auto => self.follow_auto(&visible, geometry, pts),
        };

        match chosen {
            Some(candidate) => {
                let partner = self.two_shot_partner(&visible, &candidate, geometry);
                let mut decision = self.locked_decision(&candidate, pts, notice);
                if let Some(partner) = partner {
                    let both = union(candidate.bbox, partner);
                    let (cx, cy) = both.center();
                    decision.aim.x = f64::from(cx);
                    decision.aim.y = f64::from(cy);
                    self.last_target_aim = Some(decision.aim);
                }
                decision
            }
            None => self.fallback_decision(&visible, geometry, pts, notice),
        }
    }

    /// Switches the active cast member according to the policy (unless a manual cue holds).
    fn apply_policy(&mut self, pts: Duration) {
        let policy = self.settings.cast.policy;
        if policy == SwitchPolicy::Director
            || self.manual_until.is_some_and(|until| pts < until)
            || !self.cast.has_people()
        {
            self.policy_challenger = None;
            self.calm_since = None;
            return;
        }
        let Some(active) = self.cast.active() else {
            if let Some(first) = self.cast.first_visible() {
                self.switch_cast(first, pts, false);
            }
            return;
        };
        let hold = Duration::from_millis(u64::from(self.settings.fallback.hold_ms));
        let dwell = Duration::from_millis(u64::from(self.settings.cast.activity_dwell_ms));

        // The active member left: hand over once the hold time has passed.
        if !self.cast.is_visible(active) {
            let gone_for = self
                .cast
                .last_seen(active)
                .map_or(hold, |seen| pts.saturating_sub(seen));
            if gone_for >= hold {
                let next = match policy {
                    SwitchPolicy::Activity => self
                        .most_active_visible()
                        .or_else(|| self.cast.first_visible()),
                    _ => self.cast.first_visible(),
                };
                if let Some(next) = next {
                    self.switch_cast(next, pts, false);
                }
            }
            return;
        }

        let wanted = match policy {
            SwitchPolicy::Director => return,
            SwitchPolicy::Priority => self.cast.first_visible().filter(|&i| i < active),
            SwitchPolicy::Activity => self.activity_choice(active, pts),
        };
        match wanted {
            Some(index) if index != active => {
                let since = match self.policy_challenger {
                    Some((i, since)) if i == index => since,
                    _ => {
                        self.policy_challenger = Some((index, pts));
                        pts
                    }
                };
                let needed = if policy == SwitchPolicy::Activity && index == 0 {
                    Duration::ZERO // the return delay already elapsed in activity_choice
                } else {
                    dwell
                };
                if pts.saturating_sub(since) >= needed {
                    self.switch_cast(index, pts, false);
                }
            }
            _ => self.policy_challenger = None,
        }
    }

    /// Activity policy: who should be on screen now, given the active member.
    fn activity_choice(&mut self, active: usize, pts: Duration) -> Option<usize> {
        let margin = self.settings.cast.activity_margin;
        let level = |i: usize| self.cast.activity(i).max(ACTIVITY_FLOOR);
        // A clearly more active member takes over.
        let challenger = self
            .cast
            .visible_indexes()
            .filter(|&i| i != active)
            .filter(|&i| self.cast.activity(i) > margin * level(active))
            .max_by(|&a, &b| self.cast.activity(a).total_cmp(&self.cast.activity(b)));
        if challenger.is_some() {
            self.calm_since = None;
            return challenger;
        }
        // Back to member 1 once the active member is no longer clearly more active than them.
        if active != 0 && self.cast.is_visible(0) {
            if self.cast.activity(active) > margin * level(0) {
                self.calm_since = None;
                return None;
            }
            let since = *self.calm_since.get_or_insert(pts);
            let wait = Duration::from_millis(u64::from(self.settings.cast.return_after_ms));
            if pts.saturating_sub(since) >= wait {
                self.calm_since = None;
                return Some(0);
            }
            return None;
        }
        self.calm_since = None;
        None
    }

    fn most_active_visible(&self) -> Option<usize> {
        self.cast
            .visible_indexes()
            .filter(|&i| self.cast.activity(i) >= ACTIVITY_FLOOR)
            .max_by(|&a, &b| self.cast.activity(a).total_cmp(&self.cast.activity(b)))
    }

    /// The next-priority visible member who fits in the crop together with `candidate`.
    fn two_shot_partner(
        &self,
        visible: &[Candidate<'_>],
        candidate: &Candidate<'_>,
        geometry: &ViewportGeometry,
    ) -> Option<BBox> {
        if !self.settings.cast.two_shot || !matches!(self.mode, LockMode::Cast) {
            return None;
        }
        let active = self.cast.active()?;
        let max_w = geometry.crop.width as f32 * TWO_SHOT_FILL;
        let max_h = geometry.crop.height as f32;
        self.cast
            .visible_indexes()
            .filter(|&i| i != active)
            .filter_map(|i| self.cast.visible_track(i))
            .filter_map(|id| visible.iter().find(|c| c.track.id == id))
            .map(|c| c.bbox)
            .find(|&other| {
                let both = union(candidate.bbox, other);
                both.width() <= max_w && both.height() <= max_h
            })
    }

    fn apply_commands(
        &mut self,
        frame: &Frame,
        visible: &[Candidate<'_>],
        geometry: &ViewportGeometry,
    ) -> Option<String> {
        let mut notice = None;
        for command in std::mem::take(&mut self.pending) {
            match command {
                LockCommand::Auto => self.release_to_auto(),
                LockCommand::LockAt { point } => {
                    let p = point.to_pixels(geometry.canvas);
                    match candidate_at(visible, p, geometry) {
                        Some(c) => self.follow_person(frame, c),
                        None => notice = Some(String::from("No person found at that point")),
                    }
                }
                LockCommand::LockTrack { id } => match visible.iter().find(|c| c.track.id == id) {
                    Some(c) => self.follow_person(frame, c),
                    None => notice = Some(format!("Person #{id} is not visible in the Red Zone")),
                },
                LockCommand::PickColorAt { point } => {
                    let p = point.to_pixels(geometry.canvas);
                    match sample_hsv(frame, p.x as u32, p.y as u32, 3) {
                        Some(sample) => {
                            let lock = ColorLock {
                                range: HsvRange::from_sample(sample),
                                min_ratio: DEFAULT_MIN_COLOR_RATIO,
                            };
                            self.mode = LockMode::Color(lock);
                            self.current = candidate_at(visible, p, geometry).map(|c| c.track.id);
                            self.challenger = None;
                        }
                        None => notice = Some(String::from("That point is outside the video")),
                    }
                }
                LockCommand::LockColor { lock } => {
                    self.mode = LockMode::Color(ColorLock {
                        range: lock.range.sanitized(),
                        ..lock
                    });
                    self.challenger = None;
                }
                LockCommand::SetHome { point } => self.settings.fallback.home = point,
                LockCommand::CastAdd { id } => {
                    notice = self.cast_add(frame, visible, id);
                }
                LockCommand::CastRemove { slot } => {
                    let index = usize::from(slot.max(1) - 1);
                    let was_active = self.cast.active() == Some(index);
                    if !self.cast.remove(index) {
                        notice = Some(format!("Nobody is in slot {slot}"));
                    } else if matches!(self.mode, LockMode::Cast) {
                        if self.cast.is_empty() {
                            self.release_to_auto();
                        } else if was_active {
                            let next = self.cast.first_visible().unwrap_or(0);
                            self.cue(next, frame.pts());
                        }
                    }
                }
                LockCommand::CastCue { slot } => {
                    let index = usize::from(slot.max(1) - 1);
                    if index < self.cast.len() {
                        self.cue(index, frame.pts());
                    } else {
                        notice = Some(format!("Nobody is in slot {slot}"));
                    }
                }
                LockCommand::CastRename { slot, label } => {
                    self.cast.rename(usize::from(slot.max(1) - 1), &label);
                }
                LockCommand::CastMove { slot, to } => {
                    self.cast
                        .reorder(usize::from(slot.max(1) - 1), usize::from(to.max(1) - 1));
                }
                LockCommand::CastClear => {
                    self.cast.clear();
                    if matches!(self.mode, LockMode::Cast) {
                        self.release_to_auto();
                    }
                }
                LockCommand::Recenter => {
                    self.release_to_auto();
                    self.last_target_aim = None;
                    self.recenter_until = Some(
                        frame.pts()
                            + Duration::from_millis(u64::from(self.settings.fallback.hold_ms)),
                    );
                }
            }
        }
        notice
    }

    fn release_to_auto(&mut self) {
        self.mode = LockMode::Auto;
        self.current = None;
        self.challenger = None;
        self.cast.set_active(None);
    }

    /// A click on a person: cue them if they are in the cast, else follow just them.
    fn follow_person(&mut self, frame: &Frame, candidate: &Candidate<'_>) {
        match self.cast.index_of(candidate.track.id) {
            Some(index) => self.cue(index, frame.pts()),
            None => {
                self.cast.set_active(None);
                self.lock_track(frame, candidate);
            }
        }
    }

    /// Follows cast member `index` because the operator asked for it (pauses the policy).
    fn cue(&mut self, index: usize, pts: Duration) {
        self.manual_until =
            Some(pts + Duration::from_millis(u64::from(self.settings.cast.manual_hold_ms)));
        self.switch_cast(index, pts, true);
    }

    /// Makes cast member `index` the one on screen.
    fn switch_cast(&mut self, index: usize, _pts: Duration, manual: bool) {
        let changed = self.cast.active() != Some(index) || !matches!(self.mode, LockMode::Cast);
        if changed {
            self.switch_from = self.last_target_aim.map(|aim| aim.x);
            tracing::debug!(member = index + 1, manual, "cast switch");
        }
        self.mode = LockMode::Cast;
        self.cast.set_active(Some(index));
        self.current = self.cast.visible_track(index);
        self.challenger = None;
        self.policy_challenger = None;
        self.calm_since = None;
        self.recenter_until = None;
    }

    /// Adds the visible person `id` to the cast. Starting a cast while following someone
    /// makes that person member 1 (and keeps following them).
    fn cast_add(&mut self, frame: &Frame, visible: &[Candidate<'_>], id: u64) -> Option<String> {
        let Some(c) = visible.iter().find(|c| c.track.id == id) else {
            return Some(format!("Person #{id} is not visible in the Red Zone"));
        };
        let pts = frame.pts();
        if !self.cast.has_people()
            && let LockMode::Track {
                id: followed,
                signature,
            } = self.mode.clone()
            && followed != id
            && let Ok(index) = self.cast.place(followed, signature.map(|s| *s), pts)
        {
            self.cue(index, frame.pts());
        }
        let view = cast_views(std::slice::from_ref(c))[0];
        match self.cast.add(frame, &view, pts) {
            Ok(index) => {
                if !matches!(self.mode, LockMode::Cast) {
                    self.cue(index, frame.pts());
                }
                None
            }
            Err(message) => Some(message),
        }
    }

    fn follow_cast<'a>(&mut self, visible: &[Candidate<'a>]) -> Option<Candidate<'a>> {
        let id = self
            .cast
            .active()
            .and_then(|i| self.cast.visible_track(i))?;
        let c = visible.iter().find(|c| c.track.id == id)?;
        self.current = Some(id);
        Some(Candidate {
            track: c.track,
            bbox: c.bbox,
        })
    }

    fn lock_track(&mut self, frame: &Frame, candidate: &Candidate<'_>) {
        let signature =
            AppearanceSignature::from_person(frame, candidate.bbox.to_pixel_rect(frame.size()))
                .map(Box::new);
        self.mode = LockMode::Track {
            id: candidate.track.id,
            signature,
        };
        self.current = Some(candidate.track.id);
        self.challenger = None;
        self.recenter_until = None;
    }

    fn follow_locked<'a>(
        &mut self,
        frame: &Frame,
        visible: &[Candidate<'a>],
        id: u64,
        signature: Option<Box<AppearanceSignature>>,
        pts: Duration,
    ) -> Option<Candidate<'a>> {
        if let Some(c) = visible.iter().find(|c| c.track.id == id) {
            // Slowly adapt the signature to lighting changes, only from confident sightings.
            if c.track.score >= 0.5
                && let Some(mut sig) = signature
            {
                if let Some(seen) =
                    AppearanceSignature::from_person(frame, c.bbox.to_pixel_rect(frame.size()))
                {
                    sig.blend(&seen, SIGNATURE_ADAPTATION);
                }
                self.mode = LockMode::Track {
                    id,
                    signature: Some(sig),
                };
            }
            return Some(Candidate {
                track: c.track,
                bbox: c.bbox,
            });
        }

        // The locked id is gone: try to re-identify the person among tracks that appeared
        // after we lost them (people visible at the same time cannot be our subject).
        let lost_at = self.last_seen.unwrap_or(pts);
        let window = Duration::from_millis(u64::from(self.settings.reid_window_ms));
        let within_window = pts.saturating_sub(lost_at) <= window;
        if within_window && let Some(sig) = &signature {
            let best = visible
                .iter()
                .filter(|c| {
                    c.track.first_seen + Duration::from_millis(100) >= lost_at
                        || self.cut_snap_until.is_some()
                })
                .filter_map(|c| {
                    let seen = AppearanceSignature::from_person(
                        frame,
                        c.bbox.to_pixel_rect(frame.size()),
                    )?;
                    Some((c, sig.similarity(&seen)))
                })
                .filter(|(_, similarity)| *similarity >= self.settings.reid_min_similarity)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((c, similarity)) = best {
                tracing::debug!(
                    old = id,
                    new = c.track.id,
                    similarity,
                    "re-identified locked subject"
                );
                self.mode = LockMode::Track {
                    id: c.track.id,
                    signature: signature.clone(),
                };
                self.current = Some(c.track.id);
                return Some(Candidate {
                    track: c.track,
                    bbox: c.bbox,
                });
            }
        }
        if !within_window && self.settings.fallback.action == FallbackAction::SwitchToNextSubject {
            self.release_to_auto();
        }
        None
    }

    fn follow_color<'a>(
        &mut self,
        frame: &Frame,
        visible: &[Candidate<'a>],
        lock: &ColorLock,
        pts: Duration,
    ) -> Option<Candidate<'a>> {
        let scored: Vec<(usize, f32)> = visible
            .iter()
            .enumerate()
            .map(|(i, c)| {
                (
                    i,
                    color_ratio(
                        frame,
                        torso_region(c.bbox.to_pixel_rect(frame.size())),
                        &lock.range,
                    ),
                )
            })
            .filter(|(_, ratio)| *ratio >= lock.min_ratio)
            .collect();
        self.pick_with_hysteresis(visible, &scored, pts)
    }

    fn follow_auto<'a>(
        &mut self,
        visible: &[Candidate<'a>],
        geometry: &ViewportGeometry,
        pts: Duration,
    ) -> Option<Candidate<'a>> {
        let zone = geometry.red_rect();
        let zone_area = (zone.w * zone.h).max(1.0);
        let max_dist = (zone.w * zone.w + zone.h * zone.h).sqrt().max(1.0) / 2.0;
        let centre = zone.center();
        let strategy = self.settings.auto_strategy;
        let scored: Vec<(usize, f32)> = visible
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let size = (f64::from(c.bbox.area()) / zone_area).sqrt().min(1.0) as f32;
                let (cx, cy) = c.bbox.center();
                let dist = ((f64::from(cx) - centre.x).powi(2)
                    + (f64::from(cy) - centre.y).powi(2))
                .sqrt();
                let central = (1.0 - dist / max_dist).max(0.0) as f32;
                let score = match strategy {
                    AutoStrategy::Largest => size,
                    AutoStrategy::HighestConfidence => c.track.score,
                    AutoStrategy::ClosestToCenter => central,
                    AutoStrategy::Balanced => 0.45 * size + 0.35 * central + 0.2 * c.track.score,
                };
                (i, score.max(1e-6))
            })
            .collect();
        self.pick_with_hysteresis(visible, &scored, pts)
    }

    /// Keeps the current subject unless a challenger beats it by `switch_margin` for
    /// `switch_dwell_ms`; without a valid current subject the best candidate wins immediately.
    fn pick_with_hysteresis<'a>(
        &mut self,
        visible: &[Candidate<'a>],
        scored: &[(usize, f32)],
        pts: Duration,
    ) -> Option<Candidate<'a>> {
        let (best_index, best_score) = scored.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let best_id = visible[best_index].track.id;
        let current = self.current.and_then(|id| {
            scored
                .iter()
                .find(|(i, _)| visible[*i].track.id == id)
                .copied()
        });
        let chosen_index = match current {
            None => {
                self.challenger = None;
                best_index
            }
            Some((current_index, _)) if best_id == visible[current_index].track.id => {
                self.challenger = None;
                current_index
            }
            Some((current_index, current_score)) => {
                if best_score > current_score * self.settings.switch_margin {
                    let since = match self.challenger {
                        Some((id, since)) if id == best_id => since,
                        _ => {
                            self.challenger = Some((best_id, pts));
                            pts
                        }
                    };
                    let dwell = Duration::from_millis(u64::from(self.settings.switch_dwell_ms));
                    if pts.saturating_sub(since) >= dwell {
                        self.challenger = None;
                        best_index
                    } else {
                        current_index
                    }
                } else {
                    self.challenger = None;
                    current_index
                }
            }
        };
        let c = &visible[chosen_index];
        self.current = Some(c.track.id);
        Some(Candidate {
            track: c.track,
            bbox: c.bbox,
        })
    }

    fn locked_decision(
        &mut self,
        candidate: &Candidate<'_>,
        pts: Duration,
        notice: Option<String>,
    ) -> SubjectDecision {
        let (cx, cy) = candidate.bbox.center();
        let (vx, vy) = candidate.track.velocity();
        let aim = AimPoint {
            x: f64::from(cx),
            y: f64::from(cy),
            vx,
            vy,
            glide: false,
        };
        // A cast switch across the stage cuts instead of panning.
        let far_switch = self
            .switch_from
            .take()
            .is_some_and(|from| (f64::from(cx) - from).abs() > self.cut_px);
        let snap = far_switch || self.cut_snap_until.is_some_and(|until| pts <= until);
        self.cut_snap_until = None;
        self.recenter_until = None;
        self.last_target_aim = Some(aim);
        self.last_seen = Some(pts);
        self.lost_since = None;
        self.ever_locked = true;
        if !matches!(self.mode, LockMode::Track { .. }) {
            self.current = Some(candidate.track.id);
        }
        SubjectDecision {
            aim,
            status: LockStatus::Locked,
            target_id: Some(candidate.track.id),
            confidence: candidate.track.score,
            snap,
            notice,
        }
    }

    fn fallback_decision(
        &mut self,
        visible: &[Candidate<'_>],
        geometry: &ViewportGeometry,
        pts: Duration,
        notice: Option<String>,
    ) -> SubjectDecision {
        if self.cut_snap_until.is_some_and(|until| pts > until) {
            self.cut_snap_until = None;
        }
        let centre = geometry.red_center();
        let centre_aim = AimPoint::glide_to(centre.x, centre.y);
        let decision = |aim: AimPoint, status: LockStatus| SubjectDecision {
            aim,
            status,
            target_id: None,
            confidence: 0.0,
            snap: false,
            notice: notice.clone(),
        };

        if self.recenter_until.is_some_and(|until| pts < until) {
            return decision(centre_aim, LockStatus::Searching);
        }
        if !self.ever_locked {
            // Nobody seen yet: rest at the home anchor (e.g. the podium) or the zone centre.
            let rest = self.settings.fallback.home.map_or(centre_aim, |home| {
                let p = home.to_pixels(geometry.canvas);
                AimPoint::glide_to(p.x, p.y)
            });
            return decision(rest, LockStatus::Idle);
        }
        let lost_since = *self.lost_since.get_or_insert(pts);
        let hold = Duration::from_millis(u64::from(self.settings.fallback.hold_ms));
        let held = self.last_target_aim.map_or(centre_aim, |aim| AimPoint {
            vx: 0.0,
            vy: 0.0,
            ..aim
        });
        if pts.saturating_sub(lost_since) < hold {
            return decision(held, LockStatus::Searching);
        }
        match self.settings.fallback.action {
            FallbackAction::HoldPosition => decision(held, LockStatus::Fallback),
            FallbackAction::ReturnToCenter => decision(centre_aim, LockStatus::Fallback),
            FallbackAction::HomeAnchor => {
                let aim = self.settings.fallback.home.map_or(centre_aim, |home| {
                    let p = home.to_pixels(geometry.canvas);
                    AimPoint::glide_to(p.x, p.y)
                });
                decision(aim, LockStatus::Fallback)
            }
            FallbackAction::SwitchToNextSubject => {
                let within_reid = pts.saturating_sub(lost_since)
                    < Duration::from_millis(u64::from(self.settings.reid_window_ms));
                if matches!(self.mode, LockMode::Cast) {
                    if within_reid {
                        return decision(held, LockStatus::Searching);
                    }
                    // The active member is gone: the highest-priority visible member takes over.
                    if let Some(next) = self.cast.first_visible() {
                        self.switch_cast(next, pts, false);
                        if let Some(candidate) = self.follow_cast(visible) {
                            return self.locked_decision(&candidate, pts, notice.clone());
                        }
                    }
                    return decision(held, LockStatus::Fallback);
                }
                if matches!(self.mode, LockMode::Track { .. })
                    && pts.saturating_sub(lost_since)
                        < Duration::from_millis(u64::from(self.settings.reid_window_ms))
                {
                    return decision(held, LockStatus::Searching);
                }
                self.release_to_auto();
                match self.follow_auto(visible, geometry, pts) {
                    Some(candidate) => self.locked_decision(&candidate, pts, notice.clone()),
                    None => decision(held, LockStatus::Fallback),
                }
            }
        }
    }
}

/// The smallest box holding both.
fn union(a: BBox, b: BBox) -> BBox {
    BBox::new(
        a.x1.min(b.x1),
        a.y1.min(b.y1),
        a.x2.max(b.x2),
        a.y2.max(b.y2),
    )
}

fn cast_views(visible: &[Candidate<'_>]) -> Vec<CastView> {
    visible
        .iter()
        .map(|c| CastView {
            id: c.track.id,
            bbox: c.bbox,
            first_seen: c.track.first_seen,
            score: c.track.score,
            velocity: c.track.velocity(),
        })
        .collect()
}

/// The person under a point: the smallest box containing it, else the nearest centre within
/// 6% of the canvas width.
fn candidate_at<'a, 'c>(
    visible: &'c [Candidate<'a>],
    p: PointF,
    geometry: &ViewportGeometry,
) -> Option<&'c Candidate<'a>> {
    let (x, y) = (p.x as f32, p.y as f32);
    visible
        .iter()
        .filter(|c| c.bbox.contains(x, y))
        .min_by(|a, b| a.bbox.area().total_cmp(&b.bbox.area()))
        .or_else(|| {
            let reach = 0.06 * f64::from(geometry.canvas.width);
            visible
                .iter()
                .map(|c| {
                    let (cx, cy) = c.bbox.center();
                    (c, (f64::from(cx) - p.x).hypot(f64::from(cy) - p.y))
                })
                .filter(|(_, d)| *d <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(c, _)| c)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::rgb_to_hsv;
    use crate::detect::Detection;
    use crate::frame::{PixelFormat, frame_len};
    use crate::geometry::{AspectRatio, NormRect, Size};
    use crate::track::{ByteTracker, TrackerSettings};

    const W: u32 = 960;
    const H: u32 = 540;
    const YELLOW: [u8; 3] = [240, 200, 30];
    const BLUE: [u8; 3] = [30, 70, 210];
    const RED: [u8; 3] = [210, 30, 40];

    struct Person {
        cx: f32,
        top: [u8; 3],
        size: f32,
    }

    fn geometry() -> ViewportGeometry {
        ViewportGeometry::resolve(Size::new(W, H), NormRect::FULL, AspectRatio::Portrait9x16)
            .unwrap()
    }

    fn bbox(p: &Person) -> BBox {
        BBox::from_center(p.cx, 270.0, 90.0 * p.size, 300.0 * p.size)
    }

    /// Grey stage with each person drawn as a coloured top over dark trousers.
    fn scene(people: &[Person], pts_ms: u64) -> Frame {
        let mut data = vec![70u8; frame_len(W, H, PixelFormat::Rgb8)];
        for p in people {
            let b = bbox(p);
            let mid = b.y1 + b.height() * 0.5;
            for y in b.y1.max(0.0) as u32..(b.y2 as u32).min(H) {
                for x in b.x1.max(0.0) as u32..(b.x2 as u32).min(W) {
                    let rgb = if (y as f32) < mid {
                        p.top
                    } else {
                        [25, 25, 25]
                    };
                    let i = ((y * W + x) * 3) as usize;
                    data[i..i + 3].copy_from_slice(&rgb);
                }
            }
        }
        Frame::new(W, H, PixelFormat::Rgb8, data, Duration::from_millis(pts_ms)).unwrap()
    }

    struct Rig {
        tracker: ByteTracker,
        selector: SubjectSelector,
        geometry: ViewportGeometry,
    }

    impl Rig {
        fn new(settings: SubjectSettings) -> Self {
            Self {
                tracker: ByteTracker::new(TrackerSettings::default()),
                selector: SubjectSelector::new(settings),
                geometry: geometry(),
            }
        }

        fn step(&mut self, people: &[Person], pts_ms: u64) -> SubjectDecision {
            let frame = scene(people, pts_ms);
            let detections: Vec<Detection> = people
                .iter()
                .map(|p| Detection {
                    bbox: bbox(p),
                    score: 0.9,
                    class_id: 0,
                })
                .collect();
            let tracks = self.tracker.update(&detections, frame.pts()).to_vec();
            self.selector.update(&frame, &tracks, &self.geometry)
        }

        fn id_at(&self, x: f32) -> u64 {
            self.tracker
                .tracked()
                .find(|t| (t.bbox().center().0 - x).abs() < 60.0)
                .map(|t| t.id)
                .unwrap()
        }
    }

    fn norm(x: f32, y: f32) -> NormPoint {
        NormPoint::new(f64::from(x) / f64::from(W), f64::from(y) / f64::from(H)).unwrap()
    }

    #[test]
    fn auto_mode_prefers_the_larger_central_subject() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = [
            Person {
                cx: 150.0,
                top: BLUE,
                size: 0.7,
            },
            Person {
                cx: 480.0,
                top: RED,
                size: 1.0,
            },
        ];
        let d = rig.step(&people, 0);
        assert_eq!(d.status, LockStatus::Locked);
        assert!((d.aim.x - 480.0).abs() < 1.0);
    }

    #[test]
    fn hysteresis_prevents_flapping_between_similar_people() {
        let mut rig = Rig::new(SubjectSettings {
            auto_strategy: AutoStrategy::Largest,
            ..SubjectSettings::default()
        });
        let mut targets = Vec::new();
        for step in 0..30u64 {
            // Sizes alternate by ±5%: never enough to beat the 1.35× switch margin.
            let (a, b) = if step % 2 == 0 {
                (1.0, 0.95)
            } else {
                (0.95, 1.0)
            };
            let people = [
                Person {
                    cx: 250.0,
                    top: BLUE,
                    size: a,
                },
                Person {
                    cx: 700.0,
                    top: RED,
                    size: b,
                },
            ];
            targets.push(rig.step(&people, step * 40).target_id);
        }
        assert!(targets.windows(2).all(|w| w[0] == w[1]), "{targets:?}");
    }

    #[test]
    fn a_clearly_better_subject_takes_over_after_the_dwell_time() {
        let mut rig = Rig::new(SubjectSettings {
            auto_strategy: AutoStrategy::Largest,
            ..SubjectSettings::default()
        });
        let small_first = [Person {
            cx: 250.0,
            top: BLUE,
            size: 1.0,
        }];
        rig.step(&small_first, 0);
        let both = [
            Person {
                cx: 250.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: RED,
                size: 1.6,
            },
        ];
        let first = rig.step(&both, 40);
        assert!((first.aim.x - 250.0).abs() < 5.0, "no instant switch");
        let mut last = first;
        for step in 2..30u64 {
            last = rig.step(&both, step * 40);
        }
        assert!((last.aim.x - 700.0).abs() < 5.0, "switched after dwell");
    }

    #[test]
    fn click_to_lock_follows_the_clicked_person() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = [
            Person {
                cx: 200.0,
                top: YELLOW,
                size: 0.8,
            },
            Person {
                cx: 600.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        rig.step(&people, 0);
        rig.selector.push(LockCommand::LockAt {
            point: norm(205.0, 260.0),
        });
        let d = rig.step(&people, 40);
        assert_eq!(d.target_id, Some(rig.id_at(200.0)));
        assert!(matches!(
            rig.selector.mode(),
            LockMode::Track {
                signature: Some(_),
                ..
            }
        ));
        // The bigger person never steals a click lock.
        for step in 2..20u64 {
            assert!((rig.step(&people, step * 40).aim.x - 200.0).abs() < 5.0);
        }
    }

    #[test]
    fn locked_subject_is_reidentified_after_occlusion() {
        let mut rig = Rig::new(SubjectSettings::default());
        let both = [
            Person {
                cx: 200.0,
                top: YELLOW,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        rig.step(&both, 0);
        rig.selector.push(LockCommand::LockAt {
            point: norm(200.0, 270.0),
        });
        let locked = rig.step(&both, 40).target_id;
        // The yellow person vanishes long enough for the tracker to drop them…
        let only_blue = [Person {
            cx: 700.0,
            top: BLUE,
            size: 1.0,
        }];
        for step in 2..60u64 {
            let d = rig.step(&only_blue, step * 40);
            assert_ne!(
                d.target_id,
                Some(rig.id_at(700.0)),
                "never adopts the blue person"
            );
        }
        // …and re-enters elsewhere with a brand-new track id.
        let back = [
            Person {
                cx: 450.0,
                top: YELLOW,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        rig.step(&back, 60 * 40);
        let d = rig.step(&back, 61 * 40);
        assert_eq!(d.status, LockStatus::Locked);
        assert!(
            (d.aim.x - 450.0).abs() < 5.0,
            "re-identified at {}",
            d.aim.x
        );
        assert_ne!(d.target_id, locked, "new id, same person");
    }

    fn trio() -> [Person; 3] {
        [
            Person {
                cx: 160.0,
                top: YELLOW,
                size: 1.0,
            },
            Person {
                cx: 480.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 800.0,
                top: RED,
                size: 1.0,
            },
        ]
    }

    #[test]
    fn shift_click_builds_a_cast_starting_with_the_followed_person() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = trio();
        rig.step(&people, 0);
        let (yellow, red) = (rig.id_at(160.0), rig.id_at(800.0));
        rig.selector.push(LockCommand::LockTrack { id: yellow });
        rig.step(&people, 40);
        rig.selector.push(LockCommand::CastAdd { id: red });
        let d = rig.step(&people, 80);
        assert!(matches!(rig.selector.mode(), LockMode::Cast));
        assert_eq!(
            d.target_id,
            Some(yellow),
            "adding someone doesn't move the frame"
        );
        let cast = rig.selector.cast_states();
        assert_eq!(cast.len(), 2);
        assert_eq!((cast[0].track_id, cast[0].active), (Some(yellow), true));
        assert_eq!((cast[1].slot, cast[1].track_id), (2, Some(red)));
        assert_eq!(rig.selector.cast_slot(red), Some(2));

        // Adding the same person twice explains itself.
        rig.selector.push(LockCommand::CastAdd { id: red });
        assert!(rig.step(&people, 120).notice.is_some());
    }

    #[test]
    fn cues_and_clicks_switch_between_cast_members() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(480.0), rig.id_at(800.0)];
        for id in ids {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        let d = rig.step(&people, 40);
        assert_eq!(d.target_id, Some(ids[0]), "the first member is followed");

        rig.selector.push(LockCommand::CastCue { slot: 3 });
        assert_eq!(rig.step(&people, 80).target_id, Some(ids[2]));
        // Clicking a member cues them too.
        rig.selector.push(LockCommand::LockTrack { id: ids[1] });
        assert_eq!(rig.step(&people, 120).target_id, Some(ids[1]));
        assert!(rig.selector.cast_states()[1].active);
        // Clicking someone outside the cast follows only them; the cast stays.
        rig.selector.push(LockCommand::CastRemove { slot: 1 });
        rig.step(&people, 160);
        rig.selector.push(LockCommand::LockTrack { id: ids[0] });
        rig.step(&people, 200);
        assert!(matches!(rig.selector.mode(), LockMode::Track { .. }));
        assert_eq!(rig.selector.cast_states().len(), 2);
        assert!(rig.selector.cast_states().iter().all(|m| !m.active));
        // A missing slot explains itself; Auto keeps the cast for later cues.
        rig.selector.push(LockCommand::CastCue { slot: 5 });
        assert!(rig.step(&people, 240).notice.is_some());
        rig.selector.push(LockCommand::Auto);
        rig.step(&people, 280);
        assert_eq!(rig.selector.cast_states().len(), 2);
        rig.selector.push(LockCommand::CastClear);
        rig.step(&people, 320);
        assert!(rig.selector.cast_states().is_empty());
    }

    #[test]
    fn rename_and_reorder_keep_the_active_member() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(480.0), rig.id_at(800.0)];
        for id in ids {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        rig.selector.push(LockCommand::CastCue { slot: 2 });
        rig.selector.push(LockCommand::CastRename {
            slot: 2,
            label: String::from("  Drums  "),
        });
        rig.selector.push(LockCommand::CastMove { slot: 2, to: 1 });
        let d = rig.step(&people, 40);
        let cast = rig.selector.cast_states();
        assert_eq!(cast[0].label, "Drums");
        assert!(cast[0].active);
        assert_eq!(d.target_id, Some(ids[1]));
    }

    #[test]
    fn cast_members_are_reidentified_independently() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(480.0), rig.id_at(800.0)];
        for id in [ids[0], ids[2]] {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        rig.step(&people, 40);
        // Yellow and red leave; blue stays.
        let only_blue = [Person {
            cx: 480.0,
            top: BLUE,
            size: 1.0,
        }];
        for step in 2..60u64 {
            let d = rig.step(&only_blue, step * 40);
            assert_ne!(d.target_id, Some(ids[1]), "never adopts the blue person");
        }
        // They come back swapped, with new track ids.
        let swapped = [
            Person {
                cx: 160.0,
                top: RED,
                size: 1.0,
            },
            Person {
                cx: 480.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 800.0,
                top: YELLOW,
                size: 1.0,
            },
        ];
        rig.step(&swapped, 60 * 40);
        let d = rig.step(&swapped, 61 * 40);
        let cast = rig.selector.cast_states();
        assert!(cast.iter().all(|m| m.visible), "{cast:?}");
        assert_eq!(
            cast[0].track_id,
            Some(rig.id_at(800.0)),
            "yellow found on the right"
        );
        assert_eq!(
            cast[1].track_id,
            Some(rig.id_at(160.0)),
            "red found on the left"
        );
        assert!((d.aim.x - 800.0).abs() < 5.0, "still following yellow");
    }

    #[test]
    fn a_lost_member_hands_over_to_the_next_visible_one() {
        let mut rig = Rig::new(SubjectSettings {
            fallback: FallbackSettings {
                action: FallbackAction::SwitchToNextSubject,
                ..FallbackSettings::default()
            },
            ..SubjectSettings::default()
        });
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(480.0), rig.id_at(800.0)];
        for id in [ids[0], ids[2]] {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        rig.step(&people, 40);
        let without_yellow = [
            Person {
                cx: 480.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 800.0,
                top: RED,
                size: 1.0,
            },
        ];
        let mut last = rig.step(&without_yellow, 80);
        for step in 3..200u64 {
            last = rig.step(&without_yellow, step * 40);
        }
        assert_eq!(
            last.target_id,
            Some(ids[2]),
            "member 2 takes over, not blue"
        );
        assert!(rig.selector.cast_states()[1].active);
    }

    impl Rig {
        /// Like `step`, with the person at `busy_x` moving (their top flickers frame to frame).
        fn step_busy(
            &mut self,
            people: &[Person],
            pts_ms: u64,
            busy_x: Option<f32>,
        ) -> SubjectDecision {
            let mut frame = scene(people, pts_ms);
            if let Some(x) = busy_x
                && let Some(p) = people.iter().find(|p| (p.cx - x).abs() < 1.0)
            {
                let b = bbox(p);
                let phase = (pts_ms / 40) as u32;
                let mut data = frame.data().to_vec();
                for y in b.y1.max(0.0) as u32..(b.y1 + b.height() * 0.5) as u32 {
                    for x in b.x1.max(0.0) as u32..(b.x2 as u32).min(W) {
                        if (x / 8 + y / 8 + phase).is_multiple_of(2) {
                            let i = ((y * W + x) * 3) as usize;
                            data[i..i + 3].copy_from_slice(&[245, 245, 245]);
                        }
                    }
                }
                frame = Frame::new(W, H, PixelFormat::Rgb8, data, frame.pts()).unwrap();
            }
            let detections: Vec<Detection> = people
                .iter()
                .map(|p| Detection {
                    bbox: bbox(p),
                    score: 0.9,
                    class_id: 0,
                })
                .collect();
            let tracks = self.tracker.update(&detections, frame.pts()).to_vec();
            self.selector.update(&frame, &tracks, &self.geometry)
        }
    }

    fn cast_settings(policy: SwitchPolicy) -> SubjectSettings {
        SubjectSettings {
            cast: CastSettings {
                policy,
                manual_hold_ms: 0,
                ..CastSettings::default()
            },
            ..SubjectSettings::default()
        }
    }

    #[test]
    fn priority_policy_hands_over_and_returns_to_member_one() {
        let mut rig = Rig::new(cast_settings(SwitchPolicy::Priority));
        let people = trio();
        rig.step(&people, 0);
        let (yellow, red) = (rig.id_at(160.0), rig.id_at(800.0));
        rig.selector.push(LockCommand::CastAdd { id: yellow });
        rig.selector.push(LockCommand::CastAdd { id: red });
        assert_eq!(rig.step(&people, 40).target_id, Some(yellow));
        // Member 1 steps away: after the hold time member 2 takes over.
        let without_yellow = [
            Person {
                cx: 480.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 800.0,
                top: RED,
                size: 1.0,
            },
        ];
        let mut last = rig.step(&without_yellow, 80);
        for step in 3..70u64 {
            last = rig.step(&without_yellow, step * 40);
        }
        assert_eq!(last.target_id, Some(red));
        // Member 1 comes back (new track, re-identified): after the dwell they are on again.
        for step in 70..130u64 {
            last = rig.step(&people, step * 40);
        }
        assert!(
            (last.aim.x - 160.0).abs() < 5.0,
            "back on member 1 at {}",
            last.aim.x
        );
    }

    #[test]
    fn activity_policy_follows_the_soloist_then_returns_with_a_cut() {
        let mut rig = Rig::new(SubjectSettings {
            cast: CastSettings {
                two_shot: false,
                ..cast_settings(SwitchPolicy::Activity).cast
            },
            ..SubjectSettings::default()
        });
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(480.0), rig.id_at(800.0)];
        for id in ids {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        assert_eq!(rig.step(&people, 40).target_id, Some(ids[0]));
        // The drummer (red, member 3) plays a solo.
        let mut switched_at = None;
        let mut cut = false;
        for step in 2..120u64 {
            let d = rig.step_busy(&people, step * 40, Some(800.0));
            if d.target_id == Some(ids[2]) && switched_at.is_none() {
                switched_at = Some(step);
                cut = d.snap;
            }
        }
        let switched_at = switched_at.expect("the soloist takes over");
        assert!(
            switched_at * 40 >= 1500,
            "not before the dwell ({switched_at})"
        );
        assert!(cut, "a jump across the stage cuts");
        // The solo ends: after the return delay the frame goes back to member 1.
        let mut last = rig.step(&people, 120 * 40);
        for step in 121..300u64 {
            last = rig.step(&people, step * 40);
        }
        assert_eq!(last.target_id, Some(ids[0]));
    }

    #[test]
    fn director_policy_never_switches_on_its_own() {
        let mut rig = Rig::new(cast_settings(SwitchPolicy::Director));
        let people = trio();
        rig.step(&people, 0);
        let ids = [rig.id_at(160.0), rig.id_at(800.0)];
        for id in ids {
            rig.selector.push(LockCommand::CastAdd { id });
        }
        for step in 1..150u64 {
            let d = rig.step_busy(&people, step * 40, Some(800.0));
            assert_eq!(d.target_id, Some(ids[0]));
        }
    }

    #[test]
    fn two_members_side_by_side_share_the_frame() {
        let close = [
            Person {
                cx: 430.0,
                top: YELLOW,
                size: 1.0,
            },
            Person {
                cx: 530.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        for (two_shot, expected) in [(true, 480.0), (false, 430.0)] {
            let mut rig = Rig::new(SubjectSettings {
                cast: CastSettings {
                    two_shot,
                    ..CastSettings::default()
                },
                ..SubjectSettings::default()
            });
            rig.step(&close, 0);
            rig.selector.push(LockCommand::CastAdd {
                id: rig.id_at(430.0),
            });
            rig.selector.push(LockCommand::CastAdd {
                id: rig.id_at(530.0),
            });
            let d = rig.step(&close, 40);
            assert!(
                (d.aim.x - expected).abs() < 3.0,
                "two_shot={two_shot}: {}",
                d.aim.x
            );
        }
    }

    #[test]
    fn saved_cast_names_fill_in_as_people_are_added() {
        let mut rig = Rig::new(SubjectSettings {
            cast: CastSettings {
                members: vec![String::from("Pastor"), String::from("Guitar")],
                ..CastSettings::default()
            },
            ..SubjectSettings::default()
        });
        let people = trio();
        rig.step(&people, 0);
        let names: Vec<_> = rig
            .selector
            .cast_states()
            .into_iter()
            .map(|m| m.label)
            .collect();
        assert_eq!(names, ["Pastor", "Guitar"]);
        assert!(rig.selector.cast_states().iter().all(|m| m.placeholder));
        rig.selector.push(LockCommand::CastAdd {
            id: rig.id_at(480.0),
        });
        let d = rig.step(&people, 40);
        let cast = rig.selector.cast_states();
        assert_eq!(
            (cast[0].label.as_str(), cast[0].placeholder),
            ("Pastor", false)
        );
        assert!(cast[1].placeholder);
        assert_eq!(d.target_id, Some(rig.id_at(480.0)));
    }

    #[test]
    fn outfit_colour_lock_picks_the_matching_guitarist() {
        let mut rig = Rig::new(SubjectSettings::default());
        let band = [
            Person {
                cx: 250.0,
                top: BLUE,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: YELLOW,
                size: 0.9,
            },
        ];
        rig.step(&band, 0);
        rig.selector.push(LockCommand::LockColor {
            lock: ColorLock {
                range: HsvRange::from_sample(rgb_to_hsv(YELLOW)),
                min_ratio: 0.2,
            },
        });
        for step in 1..10u64 {
            let d = rig.step(&band, step * 40);
            assert!((d.aim.x - 700.0).abs() < 5.0, "step {step}: {}", d.aim.x);
        }
    }

    #[test]
    fn eyedropper_locks_onto_the_sampled_colour() {
        let mut rig = Rig::new(SubjectSettings::default());
        let band = [
            Person {
                cx: 250.0,
                top: RED,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        rig.step(&band, 0);
        rig.selector.push(LockCommand::PickColorAt {
            point: norm(700.0, 200.0),
        });
        let d = rig.step(&band, 40);
        assert!(matches!(rig.selector.mode(), LockMode::Color(_)));
        assert!((d.aim.x - 700.0).abs() < 5.0);
    }

    #[test]
    fn fallback_holds_then_returns_to_centre() {
        let settings = SubjectSettings {
            fallback: FallbackSettings {
                hold_ms: 400,
                action: FallbackAction::ReturnToCenter,
                home: None,
            },
            ..SubjectSettings::default()
        };
        let mut rig = Rig::new(settings);
        rig.step(
            &[Person {
                cx: 200.0,
                top: RED,
                size: 1.0,
            }],
            0,
        );
        let held = rig.step(&[], 40);
        assert_eq!(held.status, LockStatus::Searching);
        assert!((held.aim.x - 200.0).abs() < 5.0, "holds the last framing");
        let later = rig.step(&[], 600);
        assert_eq!(later.status, LockStatus::Fallback);
        assert!(later.aim.glide);
        assert!((later.aim.x - f64::from(W) / 2.0).abs() < 1.0);
    }

    #[test]
    fn fallback_glides_to_the_home_anchor() {
        let settings = SubjectSettings {
            fallback: FallbackSettings {
                hold_ms: 100,
                action: FallbackAction::HomeAnchor,
                home: None,
            },
            ..SubjectSettings::default()
        };
        let mut rig = Rig::new(settings);
        rig.step(
            &[Person {
                cx: 200.0,
                top: RED,
                size: 1.0,
            }],
            0,
        );
        rig.selector.push(LockCommand::SetHome {
            point: Some(norm(800.0, 270.0)),
        });
        rig.step(&[], 40);
        let d = rig.step(&[], 400);
        assert_eq!(d.status, LockStatus::Fallback);
        assert!((d.aim.x - 800.0).abs() < 1.0);
    }

    #[test]
    fn fallback_switches_to_the_next_subject() {
        let settings = SubjectSettings {
            reid_window_ms: 200,
            fallback: FallbackSettings {
                hold_ms: 100,
                action: FallbackAction::SwitchToNextSubject,
                home: None,
            },
            ..SubjectSettings::default()
        };
        let mut rig = Rig::new(settings);
        let both = [
            Person {
                cx: 200.0,
                top: YELLOW,
                size: 1.0,
            },
            Person {
                cx: 700.0,
                top: BLUE,
                size: 1.0,
            },
        ];
        rig.step(&both, 0);
        rig.selector.push(LockCommand::LockAt {
            point: norm(200.0, 270.0),
        });
        rig.step(&both, 40);
        let only_blue = [Person {
            cx: 700.0,
            top: BLUE,
            size: 1.0,
        }];
        let mut last = rig.step(&only_blue, 80);
        for step in 3..40u64 {
            last = rig.step(&only_blue, step * 40);
        }
        assert_eq!(last.status, LockStatus::Locked);
        assert!((last.aim.x - 700.0).abs() < 5.0);
        assert_eq!(rig.selector.mode(), &LockMode::Auto);
    }

    #[test]
    fn recenter_releases_the_lock_and_glides_home() {
        let mut rig = Rig::new(SubjectSettings::default());
        let people = [Person {
            cx: 200.0,
            top: RED,
            size: 1.0,
        }];
        rig.step(&people, 0);
        rig.selector.push(LockCommand::LockAt {
            point: norm(200.0, 270.0),
        });
        rig.step(&people, 40);
        rig.selector.push(LockCommand::Recenter);
        let d = rig.step(&[], 80);
        assert_eq!(rig.selector.mode(), &LockMode::Auto);
        assert!(d.aim.glide);
        assert!((d.aim.x - f64::from(W) / 2.0).abs() < 1.0);
    }

    #[test]
    fn empty_stage_is_idle_and_bad_clicks_explain_themselves() {
        let mut rig = Rig::new(SubjectSettings::default());
        let d = rig.step(&[], 0);
        assert_eq!(d.status, LockStatus::Idle);
        rig.selector.push(LockCommand::LockAt {
            point: norm(500.0, 300.0),
        });
        let d = rig.step(&[], 40);
        assert_eq!(d.notice.as_deref(), Some("No person found at that point"));
    }

    #[test]
    fn reacquisition_after_a_scene_cut_snaps() {
        let mut rig = Rig::new(SubjectSettings::default());
        rig.step(
            &[Person {
                cx: 200.0,
                top: RED,
                size: 1.0,
            }],
            0,
        );
        rig.tracker.reset();
        rig.selector.scene_cut(Duration::from_millis(40));
        let d = rig.step(
            &[Person {
                cx: 750.0,
                top: BLUE,
                size: 1.0,
            }],
            40,
        );
        assert!(d.snap, "first acquisition after the cut snaps");
        let next = rig.step(
            &[Person {
                cx: 752.0,
                top: BLUE,
                size: 1.0,
            }],
            80,
        );
        assert!(!next.snap);
    }
}
