//! One reframing session: a live camera, or a clip being previewed or exported.
//!
//! Locks are split so the display never waits for the AI: [`Session::analyze`] holds the
//! analysis lock for the whole inference, while [`Session::viewport`] only takes the gimbal lock
//! and reads the newest published target.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use holycrop_core::analyzer::{Analyzer, ViewportDriver};
use holycrop_core::detect::{DetectError, Detection, Detector, DetectorSettings};
use holycrop_core::frame::Frame;
use holycrop_core::geometry::{
    AspectRatio, GeometryError, NormPoint, NormRect, PixelRect, RectF, Size, ViewportGeometry,
    floor_even, round_even,
};
use holycrop_core::gimbal::GimbalParams;
use holycrop_core::models::{self, DEFAULT_MODEL, ModelError, ModelStore};
use holycrop_core::profile::Profile;
use holycrop_core::subject::{LockCommand, LockStatus};
use holycrop_core::target::{LatestSlot, TargetState};
use thiserror::Error;

/// Long side of the frames the app sends for analysis. The model sees 416 px, so more detail
/// would only cost memory bandwidth.
pub const ANALYSIS_LONG_SIDE: u32 = 640;
/// Most the crop can be tightened.
pub const MAX_ZOOM: f64 = 4.0;
/// Longest gap between two drawn frames the gimbal integrates over.
const MAX_STEP_S: f64 = 0.25;
/// A tap this close to an earlier one in a clip replaces it.
const TAP_MERGE: Duration = Duration::from_millis(400);

#[derive(Debug, Error)]
pub enum SessionError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Detector(#[from] DetectError),
    #[error(transparent)]
    Geometry(#[from] GeometryError),
    #[error("cannot open the app's data folder: {0}")]
    Storage(#[from] std::io::Error),
}

type DetectorSlot = Arc<Mutex<Option<Box<dyn Detector>>>>;

/// The detector, owned by the session rather than by one analyzer: a model installed while the
/// camera is running takes effect with the next frame, and an export reuses the loaded model.
struct SharedDetector(DetectorSlot);

impl Detector for SharedDetector {
    fn name(&self) -> &str {
        "shared"
    }

    fn detect(
        &mut self,
        frame: &Frame,
        roi: PixelRect,
        settings: &DetectorSettings,
    ) -> Result<Vec<Detection>, DetectError> {
        match lock(&self.0).as_mut() {
            Some(detector) => detector.detect(frame, roi, settings),
            None => Ok(Vec::new()),
        }
    }
}

/// A person on screen, in normalized canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Person {
    pub id: u64,
    pub rect: NormRect,
    pub is_target: bool,
}

/// What the overlay draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub status: LockStatus,
    pub people: Vec<Person>,
    pub inference_ms: f32,
    /// Taps that hit nobody so far; the app shows a hint when it grows.
    pub missed_taps: u64,
    /// The detector is loaded and its last run succeeded.
    pub ai_ok: bool,
}

/// A subject choice at a moment of a clip, replayed on every pass and in the export.
#[derive(Debug, Clone, Copy)]
struct Tap {
    id: u64,
    at: Duration,
    point: NormPoint,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Framing {
    aspect: AspectRatio,
    zoom: f64,
}

struct Analysis {
    analyzer: Analyzer,
    canvas: Option<Size>,
    last: Option<Duration>,
}

struct Camera {
    driver: ViewportDriver,
    key: Option<(Size, Framing)>,
    last: Option<Duration>,
}

/// A target together with the canvas its pixels refer to.
struct Published {
    canvas: Size,
    pts: Duration,
    state: TargetState,
}

pub struct Session {
    store: ModelStore,
    profile: Profile,
    detector: DetectorSlot,
    analysis: Mutex<Analysis>,
    camera: Mutex<Camera>,
    framing: Mutex<Framing>,
    commands: Mutex<Vec<(LockCommand, Option<u64>)>>,
    timeline: Mutex<Vec<Tap>>,
    clip: AtomicBool,
    next_tap: AtomicU64,
    missed_taps: AtomicU64,
    target: LatestSlot<Published>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("clip", &self.clip)
            .finish_non_exhaustive()
    }
}

/// A panic elsewhere must not take the camera down with it: keep using the value.
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The size to scale a `canvas`-sized picture to before [`Session::analyze`].
pub fn analysis_size(canvas: Size) -> Size {
    let long = canvas.width.max(canvas.height).max(1);
    let k = (f64::from(ANALYSIS_LONG_SIDE) / f64::from(long)).min(1.0);
    let side = |v: u32| floor_even((f64::from(v) * k).round() as u32).max(2);
    Size::new(side(canvas.width), side(canvas.height))
}

/// Crop geometry with the whole picture as Red Zone, tightened by `zoom`. An upright phone
/// already films 9:16, so without zoom its crop would have no room to follow anyone.
fn geometry(canvas: Size, framing: Framing) -> Result<ViewportGeometry, GeometryError> {
    let mut g = ViewportGeometry::resolve(canvas, NormRect::FULL, framing.aspect)?;
    let shrink = |v: u32| round_even(f64::from(v) / framing.zoom).clamp(2, v.max(2));
    g.crop = Size::new(shrink(g.crop.width), shrink(g.crop.height));
    g.rail_x.1 = f64::from(g.red.right().saturating_sub(g.crop.width));
    g.rail_y.1 = f64::from(g.red.bottom().saturating_sub(g.crop.height));
    Ok(g)
}

impl Session {
    /// A session keeping its models under `data_dir`.
    pub fn new(data_dir: &Path) -> Result<Self, SessionError> {
        let store = ModelStore::new(data_dir.join("models"))?;
        Ok(Self::with(store, Arc::new(Mutex::new(None))))
    }

    fn with(store: ModelStore, detector: DetectorSlot) -> Self {
        let profile = Profile {
            // Phones have no gimbal sliders: calm on a still subject, quicker on a fast one.
            gimbal: GimbalParams {
                auto: true,
                ..GimbalParams::default()
            },
            ..Profile::default()
        };
        Self {
            analysis: Mutex::new(Analysis {
                analyzer: new_analyzer(&detector, &profile),
                canvas: None,
                last: None,
            }),
            camera: Mutex::new(Camera {
                driver: ViewportDriver::new(profile.gimbal),
                key: None,
                last: None,
            }),
            framing: Mutex::new(Framing {
                aspect: AspectRatio::Portrait9x16,
                zoom: 1.0,
            }),
            commands: Mutex::new(Vec::new()),
            timeline: Mutex::new(Vec::new()),
            clip: AtomicBool::new(false),
            next_tap: AtomicU64::new(0),
            missed_taps: AtomicU64::new(0),
            target: LatestSlot::new(),
            store,
            profile,
            detector,
        }
    }

    /// A fresh session for exporting this clip: same model, framing and subject choices.
    pub fn fork_for_export(&self) -> Self {
        let fork = Self::with(self.store.clone(), Arc::clone(&self.detector));
        *lock(&fork.framing) = *lock(&self.framing);
        lock(&fork.timeline).clone_from(&lock(&self.timeline));
        fork.clip.store(true, Ordering::Relaxed);
        fork
    }

    // ---- model -----------------------------------------------------------------------------

    pub fn is_model_installed(&self) -> bool {
        self.store
            .installed()
            .is_ok_and(|models| models.iter().any(|m| m.id == DEFAULT_MODEL))
    }

    pub fn is_model_loaded(&self) -> bool {
        lock(&self.detector).is_some()
    }

    /// Download size of the model in bytes.
    pub fn model_bytes(&self) -> u64 {
        self.store
            .manifest()
            .and_then(|m| m.find(DEFAULT_MODEL))
            .and_then(|m| m.bytes)
            .unwrap_or(0)
    }

    /// Downloads the model and verifies its SHA-256. Blocks; call it off the main thread.
    pub fn download_model(&self, progress: impl FnMut(u64)) -> Result<(), SessionError> {
        self.store
            .fetch(DEFAULT_MODEL, &AtomicBool::new(false), progress)?;
        Ok(())
    }

    /// Loads the installed model into the running session. Blocks for up to a few seconds; the
    /// camera keeps running meanwhile. A damaged file is deleted so it can be downloaded again.
    pub fn load_model(&self) -> Result<(), SessionError> {
        match self.store.resolve(DEFAULT_MODEL) {
            Ok(_) => {}
            Err(err) => {
                if matches!(err, ModelError::Corrupt { .. })
                    && let Some(entry) = self.store.manifest().and_then(|m| m.find(DEFAULT_MODEL))
                {
                    let _ = std::fs::remove_file(self.store.dir().join(&entry.file));
                }
                return Err(err.into());
            }
        }
        let detector = models::create_detector(&self.profile.detector, &self.store)?;
        self.set_detector(detector);
        Ok(())
    }

    fn set_detector(&self, detector: Box<dyn Detector>) {
        *lock(&self.detector) = Some(detector);
    }

    // ---- frames ----------------------------------------------------------------------------

    /// Whether the analysis is idle and a new frame is due. Ask before scaling a frame down.
    pub fn wants_frame(&self, pts: Duration) -> bool {
        let Ok(analysis) = self.analysis.try_lock() else {
            return false;
        };
        let period = 1.0 / f64::from(self.profile.detector.max_hz.max(1.0));
        match analysis.last {
            // Accept slightly early frames, or 30 fps sources would be analysed at 15 Hz.
            Some(last) if pts >= last => (pts - last).as_secs_f64() >= period * 0.8,
            _ => true,
        }
    }

    /// Analyses one [`analysis_size`]d frame. Runs the AI on the calling thread.
    pub fn analyze(&self, frame: &Frame) -> Result<(), SessionError> {
        let mut analysis = lock(&self.analysis);
        let canvas = frame.size();
        let framing = *lock(&self.framing);
        let geometry = geometry(canvas, framing)?;
        let pts = frame.pts();
        let clip = self.clip.load(Ordering::Relaxed);

        // A clip that looped, or a picture that changed shape, is a new scene.
        let rewound = clip && analysis.last.is_some_and(|last| pts < last);
        if rewound || analysis.canvas.is_some_and(|c| c != canvas) {
            analysis.analyzer = new_analyzer(&self.detector, &self.profile);
            analysis.last = None;
        }
        analysis.canvas = Some(canvas);

        let mut applied = Vec::new();
        if clip {
            let due = |tap: &&Tap| tap.at <= pts && analysis.last.is_none_or(|last| tap.at > last);
            let tap = lock(&self.timeline).iter().filter(due).next_back().copied();
            if let Some(Tap { id, point, .. }) = tap {
                analysis.analyzer.command(LockCommand::LockAt { point });
                applied.push(id);
            }
        }
        for (command, tap) in std::mem::take(&mut *lock(&self.commands)) {
            analysis.analyzer.command(command);
            applied.extend(tap);
        }
        analysis.last = Some(pts);

        let state = analysis.analyzer.analyze(frame, &geometry);
        if state.notice.is_some() {
            self.missed_taps.fetch_add(1, Ordering::Relaxed);
            lock(&self.timeline).retain(|tap| !applied.contains(&tap.id));
        }
        self.target.publish(Published { canvas, pts, state });
        Ok(())
    }

    /// Advances the virtual gimbal to `pts` and returns the crop for a `canvas`-sized picture,
    /// normalized. Never waits for the AI.
    pub fn viewport(&self, canvas: Size, pts: Duration) -> Result<NormRect, SessionError> {
        let framing = *lock(&self.framing);
        // The gimbal always works in analysis pixels, whatever size the camera delivers.
        let space = analysis_size(canvas);
        let geometry_small = geometry(space, framing)?;
        let mut camera = lock(&self.camera);
        if camera.key.is_none_or(|(size, _)| size != space)
            || camera.last.is_some_and(|last| pts < last)
        {
            camera.driver.reset();
            camera.last = None;
        }
        camera.key = Some((space, framing));
        let dt = camera
            .last
            .map_or(0.0, |last| pts.saturating_sub(last).as_secs_f64())
            .min(MAX_STEP_S);
        camera.last = Some(pts);
        let target = self.target.latest().filter(|t| t.canvas == space);
        let small = camera.driver.step(
            &geometry_small,
            target.as_deref().map(|t| &t.state),
            pts,
            dt,
        );

        // Size the crop on the real picture, so rounding does not distort the output.
        let full = geometry(canvas, framing)?;
        let (kx, ky) = (
            f64::from(canvas.width) / f64::from(space.width),
            f64::from(canvas.height) / f64::from(space.height),
        );
        let center = small.center();
        Ok(normalize(
            full.viewport_centered_at(center.x * kx, center.y * ky),
            canvas,
        ))
    }

    pub fn snapshot(&self) -> Snapshot {
        let latest = self.target.latest();
        let people = latest.as_deref().map_or_else(Vec::new, |t| {
            t.state
                .boxes
                .iter()
                .map(|b| Person {
                    id: b.id,
                    rect: normalize(
                        RectF::new(
                            f64::from(b.bbox.x1),
                            f64::from(b.bbox.y1),
                            f64::from(b.bbox.width()),
                            f64::from(b.bbox.height()),
                        ),
                        t.canvas,
                    ),
                    is_target: b.is_target,
                })
                .collect()
        });
        let state = latest.as_deref().map(|t| &t.state);
        Snapshot {
            status: state.map_or(LockStatus::Idle, |s| s.status),
            people,
            inference_ms: state.map_or(0.0, |s| s.inference_ms),
            missed_taps: self.missed_taps.load(Ordering::Relaxed),
            ai_ok: state.is_none_or(|s| s.error.is_none()),
        }
    }

    // ---- controls --------------------------------------------------------------------------

    /// Follow the person under a normalized point of the whole picture.
    pub fn tap(&self, x: f64, y: f64) {
        let clamp = |v: f64| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            }
        };
        let point = NormPoint {
            x: clamp(x),
            y: clamp(y),
        };
        let mut id = None;
        if self.clip.load(Ordering::Relaxed) {
            let tap = Tap {
                id: self.next_tap.fetch_add(1, Ordering::Relaxed),
                at: self.target.latest().map_or(Duration::ZERO, |t| t.pts),
                point,
            };
            let mut timeline = lock(&self.timeline);
            timeline.retain(|t| t.at.abs_diff(tap.at) > TAP_MERGE);
            timeline.push(tap);
            timeline.sort_by_key(|t| t.at);
            id = Some(tap.id);
        }
        lock(&self.commands).push((LockCommand::LockAt { point }, id));
    }

    /// Let the engine choose whom to follow, forgetting every tap.
    pub fn follow_auto(&self) {
        lock(&self.timeline).clear();
        let mut commands = lock(&self.commands);
        commands.clear();
        commands.push((LockCommand::Auto, None));
    }

    pub fn set_aspect(&self, aspect: AspectRatio) {
        lock(&self.framing).aspect = aspect;
    }

    /// `1.0` is the largest crop that fits; `2.0` shows half of it.
    pub fn set_zoom(&self, zoom: f64) {
        if zoom.is_finite() {
            lock(&self.framing).zoom = zoom.clamp(1.0, MAX_ZOOM);
        }
    }

    /// Starts over for a new source. In clip mode, taps are remembered with their position in
    /// the clip, so a loop and the export repeat them.
    pub fn reset(&self, clip: bool) {
        let mut analysis = lock(&self.analysis);
        analysis.analyzer = new_analyzer(&self.detector, &self.profile);
        analysis.canvas = None;
        analysis.last = None;
        self.clip.store(clip, Ordering::Relaxed);
        lock(&self.timeline).clear();
        lock(&self.commands).clear();
        self.target.clear();
        let mut camera = lock(&self.camera);
        camera.driver.reset();
        camera.key = None;
        camera.last = None;
    }
}

fn new_analyzer(detector: &DetectorSlot, profile: &Profile) -> Analyzer {
    Analyzer::new(
        Box::new(SharedDetector(Arc::clone(detector))),
        profile.analyzer_settings(),
    )
}

fn normalize(rect: RectF, canvas: Size) -> NormRect {
    let (w, h) = (
        f64::from(canvas.width.max(1)),
        f64::from(canvas.height.max(1)),
    );
    NormRect {
        x: rect.x / w,
        y: rect.y / h,
        w: rect.w / w,
        h: rect.h / h,
    }
}

#[cfg(test)]
mod tests {
    use holycrop_core::detect::BBox;
    use holycrop_core::frame::PixelFormat;

    use super::*;

    const LANDSCAPE: Size = Size::new(3840, 2160);
    const PORTRAIT: Size = Size::new(2160, 3840);

    /// Two people: one standing at 25% of the width, one at 75%.
    struct TwoPeople;

    impl Detector for TwoPeople {
        fn name(&self) -> &str {
            "two people"
        }
        fn detect(
            &mut self,
            frame: &Frame,
            _roi: PixelRect,
            _settings: &DetectorSettings,
        ) -> Result<Vec<Detection>, DetectError> {
            let (w, h) = (frame.width() as f32, frame.height() as f32);
            Ok([0.25, 0.75]
                .map(|x| Detection {
                    bbox: BBox::from_center(w * x, h * 0.6, w * 0.1, h * 0.6),
                    score: 0.9,
                    class_id: 0,
                })
                .to_vec())
        }
    }

    fn session(name: &str) -> Session {
        let dir = std::env::temp_dir().join(format!("hc-mobile-{}-{name}", std::process::id()));
        Session::new(&dir).unwrap()
    }

    /// Plays `range` (in 40 ms frames) and returns the horizontal centre of the last crop.
    fn play(s: &Session, canvas: Size, range: std::ops::Range<u64>) -> f64 {
        let size = analysis_size(canvas);
        let mut center = f64::NAN;
        for i in range {
            let pts = Duration::from_millis(i * 40);
            let frame =
                Frame::solid(size.width, size.height, PixelFormat::Rgba8, [90; 3], pts).unwrap();
            s.analyze(&frame).unwrap();
            center = s.viewport(canvas, pts).unwrap().center().x;
        }
        center
    }

    #[test]
    fn a_model_loaded_while_running_starts_following() {
        let s = session("swap");
        assert!((play(&s, LANDSCAPE, 0..25) - 0.5).abs() < 1e-6);
        assert!(s.snapshot().people.is_empty());
        s.set_detector(Box::new(TwoPeople));
        let center = play(&s, LANDSCAPE, 25..150);
        assert_eq!(s.snapshot().people.len(), 2);
        assert!((center - 0.5).abs() > 0.15, "still centred at {center}");
    }

    #[test]
    fn tapping_a_person_follows_them() {
        let s = session("tap");
        s.set_detector(Box::new(TwoPeople));
        play(&s, LANDSCAPE, 0..20);
        s.tap(0.75, 0.5);
        assert!((play(&s, LANDSCAPE, 20..150) - 0.75).abs() < 0.06);
        s.tap(0.25, 0.5);
        assert!((play(&s, LANDSCAPE, 150..300) - 0.25).abs() < 0.06);
        assert_eq!(s.snapshot().missed_taps, 0);
        s.tap(0.5, 0.05);
        play(&s, LANDSCAPE, 300..302);
        assert_eq!(s.snapshot().missed_taps, 1);
    }

    #[test]
    fn a_clip_repeats_its_taps_on_every_pass_and_in_the_export() {
        let s = session("clip");
        s.set_detector(Box::new(TwoPeople));
        s.reset(true);
        play(&s, LANDSCAPE, 0..50);
        s.tap(0.75, 0.5);
        let first = play(&s, LANDSCAPE, 50..200);
        s.tap(0.5, 0.02); // nobody there: must not be repeated
        play(&s, LANDSCAPE, 200..210);
        let again = play(&s, LANDSCAPE, 0..200);
        let export = s.fork_for_export();
        let exported = play(&export, LANDSCAPE, 0..200);
        for center in [first, again, exported] {
            assert!((center - 0.75).abs() < 0.06, "{center}");
        }
        play(&s, LANDSCAPE, 200..220);
        assert_eq!(s.snapshot().missed_taps, 1);
    }

    #[test]
    fn crops_keep_their_shape_and_stay_inside() {
        let s = session("shape");
        for canvas in [LANDSCAPE, PORTRAIT, Size::new(1920, 1080)] {
            for (aspect, ratio) in [
                (AspectRatio::Portrait9x16, 9.0 / 16.0),
                (AspectRatio::Portrait4x5, 0.8),
                (AspectRatio::Square, 1.0),
            ] {
                for zoom in [1.0, 1.5, 2.0] {
                    s.set_aspect(aspect);
                    s.set_zoom(zoom);
                    let r = s.viewport(canvas, Duration::ZERO).unwrap();
                    let shape = r.w * f64::from(canvas.width) / (r.h * f64::from(canvas.height));
                    assert!((shape / ratio - 1.0).abs() < 0.004, "{canvas:?} {aspect:?}");
                    assert!(r.x >= 0.0 && r.y >= 0.0);
                    assert!(r.right() <= 1.0 + 1e-9 && r.bottom() <= 1.0 + 1e-9);
                }
            }
        }
    }

    #[test]
    fn an_upright_phone_follows_when_zoomed() {
        let s = session("upright");
        s.set_detector(Box::new(TwoPeople));
        s.set_zoom(2.0);
        play(&s, PORTRAIT, 0..20);
        s.tap(0.75, 0.6);
        assert!(play(&s, PORTRAIT, 20..200) > 0.65);
    }

    #[test]
    fn frames_are_paced() {
        let s = session("pace");
        assert!(s.wants_frame(Duration::ZERO));
        play(&s, LANDSCAPE, 0..1);
        assert!(!s.wants_frame(Duration::from_millis(16)));
        assert!(s.wants_frame(Duration::from_millis(33)));
    }
}
