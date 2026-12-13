# Plan: click-to-track and the multi-subject cast (v0.2)

Goal: the preview *is* the controller. Click a person and the vertical frame glides to them like a
gimbal; click several people and Holy Crop directs between them by priority, by hand or by
activity. No tool modes and no settings are needed for the basic case.

## What exists today (v0.1)

* `SubjectSelector` (`crates/holycrop-core/src/subject.rs`): `LockMode::{Auto, Color, Track}`,
  one locked track, appearance re-identification (`AppearanceSignature`, `reid_window_ms`),
  switch margin/dwell hysteresis, fallback actions and the home anchor.
* `LockCommand::{LockAt, LockTrack, …}` reach the tracker thread through `Analyzer::command`.
* UI: `StageEditor.svelte` locks only when the *Click Person to Lock* tool is selected; the
  default `zone` tool ignores a plain click inside the zone.
* `TargetState.boxes` already carries every confirmed track to the UI at ~15 Hz.
* The crop size is fixed by the Dual-Frame invariant (`crop_h = red_h`); the gimbal moves it,
  never zooms it.

## Milestone 1: click-to-track by default (small, ship first) — implemented

**Behaviour**
* Hover over a person in the wide preview: their box highlights and the cursor becomes a
  pointer.
* Click: lock onto them (existing `lockTrack` / `lockAt`); the frame glides there with the
  normal gimbal.
* Click empty space inside the zone, or press `Esc`: back to automatic.
* Dragging still moves or resizes the Red Zone, so a click is told apart from a drag by the
  existing 3 px threshold.
* The locked person gets a solid outline and a small "Following" tag; automatic mode shows thin
  outlines.

**Work**
* `StageEditor.svelte`: in the `zone` tool, a non-moving click on a box (or inside the zone) sends
  the lock command; hit-testing and hover state come from `boxes`. The *Click Person to Lock*
  tool button disappears (*Outfit colour* and *Home* stay as tools).
* The vertical preview gets the same click target (click on the person in the 9:16 output).
* Manual and in-app hints updated.

**Done when** a first-time user locks onto someone without reading anything; covered by the
existing selector tests plus a UI hit-test unit test.

## Milestone 2: the cast — implemented (profile persistence and global shortcuts still open)

A *cast* is an ordered list of up to 6 people picked by clicking (shift-click or a "+" on the
hover tag adds; a plain click still means "follow only this one").

**Model** (`holycrop-core`)
```rust
pub struct CastMember {
    pub slot: u8,                       // 1..=6, shown as the chip number and hotkey
    pub label: String,                  // "Pastor", "Drums"…, editable
    pub track: Option<u64>,             // current track id, rebound after occlusion
    signature: Option<AppearanceSignature>,
    pub color: Option<ColorLock>,       // optional outfit lock for long sessions
}
pub enum LockMode { Auto, Color(..), Track{..}, Cast(Cast) }
pub struct Cast { members: Vec<CastMember>, active: u8, policy: SwitchPolicy }
```
* Each member is re-identified independently (appearance first, outfit colour if set), so a
  drummer hidden behind cymbals keeps their slot.
* New `LockCommand`s: `AddToCast{point|id}`, `RemoveFromCast{slot}`, `ReorderCast{slots}`,
  `Cue{slot}`, `SetPolicy{..}`, `RenameMember{slot,label}`.
* `TargetState` gains `cast: Vec<CastMemberState>` (slot, label, track, visible, activity, active).
* Cast members are runtime state like track locks. Labels, order and outfit colours can be saved
  in the profile (`schemaVersion` bump plus a migration) so a weekly service starts with the same
  cast; the people are matched again when first seen.

**UI**
* A chip row under the preview: `① Pastor ② Guitar ③ Drums`, drag to reorder, click to cue,
  double-click to rename. Chips show *on screen*, *off screen* and *active* states.
* Number keys `1`–`6` cue a member while the app is focused; global shortcuts (Tauri
  global-shortcut plugin, opt-in) let an operator cue from inside OBS.

## Milestone 3: switching policies

`SwitchPolicy` (Pro mode, with a one-line choice in Simple mode):

1. **Director**: only manual cues move the frame. Predictable; the default for live services.
2. **Priority**: follow the highest-priority member that is visible; when they leave, go to the
   next. Covers "frontman, but somebody else when he walks off".
3. **Activity**: follow the frontman (#1) unless another member's activity score is
   `activity_margin`× higher for `activity_dwell_ms` (default 2 s); return to #1 after
   `return_after_ms` (default 4 s) of calm. Manual cues always win and pause auto-switching
   for `manual_hold_ms`.

**Activity score** (per member, computed on the tracker thread, cheap):
* box-normalized motion energy: frame difference inside the person's box, scaled by box
  area, smoothed with an exponential moving average;
* plus the movement of the box centre (stepping forward, walking the stage).

* **stage light**: mean brightness inside the box relative to the zone. Lighting operators put
  the spotlight on the soloist or the speaker, so the light does the "listening";
* **stepping forward**: the box growing or moving down in the frame (towards the audience), the
  usual move at the start of a solo.

Every signal comes from the picture; no microphone or audio interface is involved. Drum and
guitar solos, spotlit soloists and gesturing speakers score high; a still singer in flat light
does not, which is why the Director and Priority policies exist.

Optional v0.3 signal, also video-only: **talking detection** from mouth movement (a small
face-landmark ONNX model run on the member's head crop at a few Hz), for several speakers on one
stage. Tuned against recorded clips (see Testing).

**Transitions**
* Glide by default (the existing gimbal, with a "transition speed" multiplier).
* Hard cut when the target is more than `cut_distance` (default 60 % of the zone width) away,
  through the existing snap path: a long pan across a stage looks worse than a cut.
* **Two-shot**: if the active member and the next-priority visible member both fit inside one
  crop width, aim at their midpoint. This needs no zoom and keeps the Dual-Frame invariant.
  True zoom-out group shots would change the crop-size invariant and are out of scope.

## Later (not in v0.2)

* **Audio-driven focus** (optional, needs a multi-channel interface; nothing above depends on it):
  map input channels (drum mic, pulpit mic, guitar DI) to cast members
  and add audio level to the activity score; the only reliable way to catch a still singer or a
  speaker who doesn't move.
* Stream Deck / MIDI / OBS hotkey cues.
* Cast-aware export: cues recorded during live output saved as an edit list and reused for a
  clean re-render.

## Testing

* Unit tests in `subject.rs` with synthetic tracks: cue switching, priority fallback when a
  member leaves, activity hysteresis (no ping-pong), manual hold, two-shot midpoint, cut versus
  glide decisions, and re-binding after occlusion.
* Activity-score tests on synthetic frames (moving versus static box).
* A replay harness for the CLI: `holycrop-cli run --cast cast.json --policy activity` on recorded
  band and sermon clips, writing the chosen slot per second to a JSON log for tuning.
* `pnpm run check`, plus manual QA in the app with a live camera and OBS.

## Order and size

| Milestone | Effort | Ship |
|---|---|---|
| 1. Click-to-track default | ~1 day | can go out alone as 0.1.1 |
| 2. Cast model + chips + hotkeys | ~3–4 days | with 3 |
| 3. Policies, activity score, transitions, two-shot | ~3–4 days | 0.2.0 |
