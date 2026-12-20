//! Capture producer thread: drains a source as fast as it delivers into a lock-free
//! latest-frame slot (never queueing stale frames), with automatic reconnects.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{FrameSource, Interrupt, SourceError};
use crate::frame::Frame;
use crate::geometry::Size;
use crate::target::LatestSlot;

/// Opens (or re-opens after a drop) the source. Called on the capture thread, so it can also
/// re-resolve expired signed stream URLs on every reconnect.
pub type SourceOpener = Box<dyn FnMut() -> Result<Box<dyn FrameSource>, SourceError> + Send>;

/// Reconnect back-off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReconnectPolicy {
    /// `None` retries forever (live shows); `Some(n)` gives up after `n` consecutive failures.
    pub max_attempts: Option<u32>,
    pub initial_delay: Duration,
    pub max_delay: Duration,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            max_attempts: None,
            initial_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(8),
        }
    }
}

impl ReconnectPolicy {
    /// Delay before attempt `attempt` (1-based), doubling up to `max_delay`.
    pub fn delay(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.saturating_sub(1).min(16));
        self.initial_delay
            .saturating_mul(factor)
            .min(self.max_delay)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrabberConfig {
    pub reconnect: ReconnectPolicy,
    /// Uniform frames (blank / placeholder images some USB cameras such as Canon DSLRs emit
    /// while negotiating access) are skipped for this long after (re)connecting.
    pub warmup: Duration,
    /// A source that delivers nothing for this long after connecting is restarted…
    pub first_frame_timeout: Duration,
    /// …and so is one that stops delivering for this long once live.
    pub stall_timeout: Duration,
}

impl Default for GrabberConfig {
    fn default() -> Self {
        Self {
            reconnect: ReconnectPolicy::default(),
            warmup: Duration::from_secs(6),
            first_frame_timeout: Duration::from_secs(10),
            stall_timeout: Duration::from_secs(5),
        }
    }
}

/// Capture state for the UI and notifications.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CaptureStatus {
    Connecting,
    /// Connected but only blank or placeholder frames so far.
    WarmingUp {
        source: String,
    },
    Live {
        source: String,
        width: u32,
        height: u32,
        fps: f64,
    },
    Reconnecting {
        attempt: u32,
        delay_ms: u64,
        reason: String,
    },
    /// A finite source (file) reached its end.
    Ended,
    Failed {
        reason: String,
    },
    Stopped,
}

impl CaptureStatus {
    /// Short lowercase label for logs and status lines.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::WarmingUp { .. } => "warming up",
            Self::Live { .. } => "live",
            Self::Reconnecting { .. } => "reconnecting",
            Self::Ended => "ended",
            Self::Failed { .. } => "failed",
            Self::Stopped => "stopped",
        }
    }
}

/// Counters readable from any thread.
#[derive(Debug, Default)]
pub struct CaptureStats {
    pub frames: AtomicU64,
    pub skipped_warmup: AtomicU64,
    pub reconnects: AtomicU64,
    /// Measured capture rate × 100.
    fps_x100: AtomicU64,
}

impl CaptureStats {
    pub fn fps(&self) -> f64 {
        self.fps_x100.load(Ordering::Relaxed) as f64 / 100.0
    }
}

/// What the watchdog and `stop` need to abort a read blocked on a stalled source.
#[derive(Default)]
struct Liveness {
    /// Interrupts the source currently being read.
    interrupt: Mutex<Option<Interrupt>>,
    /// Milliseconds since the grabber started at which the current session opened, and at
    /// which it last delivered a frame (`0` = none yet).
    opened_ms: AtomicU64,
    last_frame_ms: AtomicU64,
    /// Set when the watchdog aborted the session (so the end of stream means a drop).
    tripped: AtomicBool,
}

impl Liveness {
    fn interrupt(&self) {
        let handle = self
            .interrupt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(handle) = handle {
            handle();
        }
    }

    fn set_interrupt(&self, handle: Option<Interrupt>) {
        *self
            .interrupt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = handle;
    }
}

/// Handle to the capture thread.
pub struct LatestFrameGrabber {
    slot: Arc<LatestSlot<Frame>>,
    status: Arc<Mutex<CaptureStatus>>,
    stats: Arc<CaptureStats>,
    stop: Arc<AtomicBool>,
    liveness: Arc<Liveness>,
    handle: Option<JoinHandle<()>>,
    watchdog: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for LatestFrameGrabber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LatestFrameGrabber")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl LatestFrameGrabber {
    /// Starts capturing on a dedicated thread.
    pub fn start(opener: SourceOpener, config: GrabberConfig) -> Self {
        let slot = Arc::new(LatestSlot::new());
        let status = Arc::new(Mutex::new(CaptureStatus::Connecting));
        let stats = Arc::new(CaptureStats::default());
        let stop = Arc::new(AtomicBool::new(false));
        let liveness = Arc::new(Liveness::default());
        let clock = Instant::now();
        let worker = Worker {
            slot: Arc::clone(&slot),
            status: Arc::clone(&status),
            stats: Arc::clone(&stats),
            stop: Arc::clone(&stop),
            liveness: Arc::clone(&liveness),
            clock,
            config,
        };
        let handle = thread::Builder::new()
            .name(String::from("holycrop-capture"))
            .spawn(move || worker.run(opener))
            .ok();
        let watchdog = {
            let (stop, liveness) = (Arc::clone(&stop), Arc::clone(&liveness));
            let timeouts = (config.first_frame_timeout, config.stall_timeout);
            thread::Builder::new()
                .name(String::from("holycrop-capture-watchdog"))
                .spawn(move || watch(&stop, &liveness, clock, timeouts))
                .ok()
        };
        if handle.is_none() {
            set(
                &status,
                CaptureStatus::Failed {
                    reason: String::from("could not start the capture thread"),
                },
            );
        }
        Self {
            slot,
            status,
            stats,
            stop,
            liveness,
            handle,
            watchdog,
        }
    }

    /// The latest-frame slot shared with the tracker and render threads.
    pub fn frames(&self) -> Arc<LatestSlot<Frame>> {
        Arc::clone(&self.slot)
    }

    pub fn status(&self) -> CaptureStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or(CaptureStatus::Failed {
                reason: String::from("status unavailable"),
            })
    }

    pub fn stats(&self) -> Arc<CaptureStats> {
        Arc::clone(&self.stats)
    }

    /// Whether the capture thread has exited (ended, failed or stopped).
    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Stops capturing and waits for the thread. Blocking sources are abandoned after the
    /// current read returns.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // A read blocked on a device that never delivers would otherwise hang the join.
        self.liveness.interrupt();
        for handle in [self.handle.take(), self.watchdog.take()]
            .into_iter()
            .flatten()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for LatestFrameGrabber {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set(status: &Mutex<CaptureStatus>, value: CaptureStatus) {
    if let Ok(mut guard) = status.lock() {
        *guard = value;
    }
}

struct Worker {
    slot: Arc<LatestSlot<Frame>>,
    status: Arc<Mutex<CaptureStatus>>,
    stats: Arc<CaptureStats>,
    stop: Arc<AtomicBool>,
    liveness: Arc<Liveness>,
    clock: Instant,
    config: GrabberConfig,
}

enum SessionEnd {
    Stopped,
    Ended,
    Dropped(String),
}

/// Restarts a session whose source stopped delivering frames (a device that never starts,
/// for example because camera access was granted after it opened, or one that stalls).
fn watch(
    stop: &AtomicBool,
    liveness: &Liveness,
    clock: Instant,
    (first_frame_timeout, stall_timeout): (Duration, Duration),
) {
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(250));
        let now = clock.elapsed().as_millis() as u64;
        let opened = liveness.opened_ms.load(Ordering::Relaxed);
        if opened == 0 || liveness.tripped.load(Ordering::Relaxed) {
            continue;
        }
        let last = liveness.last_frame_ms.load(Ordering::Relaxed);
        let stalled = if last == 0 {
            now.saturating_sub(opened) > first_frame_timeout.as_millis() as u64
        } else {
            now.saturating_sub(last) > stall_timeout.as_millis() as u64
        };
        if stalled {
            tracing::warn!(
                first_frame = last == 0,
                "source stopped delivering frames; restarting it"
            );
            liveness.tripped.store(true, Ordering::Relaxed);
            liveness.interrupt();
        }
    }
}

impl Worker {
    fn now_ms(&self) -> u64 {
        (self.clock.elapsed().as_millis() as u64).max(1)
    }

    fn run(self, mut opener: SourceOpener) {
        let clock = self.clock;
        let mut seq = 0u64;
        let mut failures = 0u32;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                set(&self.status, CaptureStatus::Stopped);
                return;
            }
            set(&self.status, CaptureStatus::Connecting);
            let reason = match opener() {
                Ok(mut source) => {
                    failures = 0;
                    self.liveness.set_interrupt(source.interrupt_handle());
                    self.liveness.tripped.store(false, Ordering::Relaxed);
                    self.liveness.last_frame_ms.store(0, Ordering::Relaxed);
                    self.liveness
                        .opened_ms
                        .store(self.now_ms(), Ordering::Relaxed);
                    let end = self.session(source.as_mut(), clock, &mut seq);
                    self.liveness.opened_ms.store(0, Ordering::Relaxed);
                    self.liveness.set_interrupt(None);
                    let tripped = self.liveness.tripped.swap(false, Ordering::Relaxed);
                    match end {
                        _ if self.stop.load(Ordering::Relaxed) => {
                            set(&self.status, CaptureStatus::Stopped);
                            return;
                        }
                        SessionEnd::Stopped => {
                            set(&self.status, CaptureStatus::Stopped);
                            return;
                        }
                        _ if tripped => String::from("the source stopped delivering frames"),
                        SessionEnd::Ended => {
                            set(&self.status, CaptureStatus::Ended);
                            return;
                        }
                        SessionEnd::Dropped(reason) => reason,
                    }
                }
                Err(err) if err.is_permanent() => {
                    tracing::warn!(error = %err, "source cannot be opened");
                    set(
                        &self.status,
                        CaptureStatus::Failed {
                            reason: err.to_string(),
                        },
                    );
                    return;
                }
                Err(err) => err.to_string(),
            };
            failures += 1;
            if self
                .config
                .reconnect
                .max_attempts
                .is_some_and(|max| failures > max)
            {
                set(&self.status, CaptureStatus::Failed { reason });
                return;
            }
            let delay = self.config.reconnect.delay(failures);
            tracing::info!(attempt = failures, delay_ms = delay.as_millis() as u64, %reason, "reconnecting source");
            self.stats.reconnects.fetch_add(1, Ordering::Relaxed);
            set(
                &self.status,
                CaptureStatus::Reconnecting {
                    attempt: failures,
                    delay_ms: delay.as_millis() as u64,
                    reason,
                },
            );
            self.sleep(delay);
        }
    }

    /// Reads one connection until it ends, drops or we are stopped.
    fn session(&self, source: &mut dyn FrameSource, clock: Instant, seq: &mut u64) -> SessionEnd {
        let name = source.describe();
        let connected = Instant::now();
        let mut live = false;
        let mut window = (Instant::now(), 0u32);
        set(
            &self.status,
            CaptureStatus::WarmingUp {
                source: name.clone(),
            },
        );
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return SessionEnd::Stopped;
            }
            let frame = match source.next_frame() {
                Ok(Some(frame)) => {
                    self.liveness
                        .last_frame_ms
                        .store(self.now_ms(), Ordering::Relaxed);
                    frame
                }
                Ok(None) => return SessionEnd::Ended,
                Err(err) => return SessionEnd::Dropped(err.to_string()),
            };
            if !live && connected.elapsed() < self.config.warmup && is_uniform(&frame) {
                self.stats.skipped_warmup.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if !live {
                live = true;
                let size: Size = frame.size();
                set(
                    &self.status,
                    CaptureStatus::Live {
                        source: name.clone(),
                        width: size.width,
                        height: size.height,
                        fps: source.fps(),
                    },
                );
            }
            *seq += 1;
            // Live timeline: monotonic wall-clock time, continuous across reconnects.
            self.slot
                .publish(frame.with_pts(clock.elapsed()).with_seq(*seq));
            self.stats.frames.fetch_add(1, Ordering::Relaxed);
            window.1 += 1;
            let elapsed = window.0.elapsed();
            if elapsed >= Duration::from_secs(1) {
                let fps = f64::from(window.1) / elapsed.as_secs_f64();
                self.stats
                    .fps_x100
                    .store((fps * 100.0).round() as u64, Ordering::Relaxed);
                window = (Instant::now(), 0);
            }
        }
    }

    fn sleep(&self, total: Duration) {
        let deadline = Instant::now() + total;
        while Instant::now() < deadline && !self.stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(25));
        }
    }
}

/// True for blank or flat placeholder frames (very low luminance variance on a sparse grid).
pub(crate) fn is_uniform(frame: &Frame) -> bool {
    let (w, h) = (frame.width(), frame.height());
    let mut samples = Vec::with_capacity(256);
    for gy in 0..16 {
        for gx in 0..16 {
            if let Some([r, g, b]) = frame.rgb_at(w * (2 * gx + 1) / 32, h * (2 * gy + 1) / 32) {
                samples.push(0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b));
            }
        }
    }
    if samples.is_empty() {
        return true;
    }
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    let variance = samples.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / samples.len() as f64;
    variance < 4.0
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::frame::{PixelFormat, frame_len};
    use crate::media::MediaError;

    fn textured(seq: u64) -> Frame {
        let (w, h) = (64u32, 36u32);
        let mut data = vec![0u8; frame_len(w, h, PixelFormat::Rgb8)];
        for (i, px) in data.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let v = ((i as u64 * 7 + seq * 13) % 255) as u8;
            px.copy_from_slice(&[v, v, v]);
        }
        Frame::new(w, h, PixelFormat::Rgb8, data, Duration::ZERO).unwrap()
    }

    fn blank() -> Frame {
        Frame::solid(64, 36, PixelFormat::Rgb8, [0, 0, 0], Duration::ZERO).unwrap()
    }

    /// Scripted source: plays `frames` (None = end, Err = drop).
    struct Script {
        steps: VecDeque<Result<Option<Frame>, String>>,
    }

    impl FrameSource for Script {
        fn describe(&self) -> String {
            String::from("script")
        }
        fn size(&self) -> Size {
            Size::new(64, 36)
        }
        fn fps(&self) -> f64 {
            30.0
        }
        fn next_frame(&mut self) -> Result<Option<Frame>, SourceError> {
            thread::sleep(Duration::from_millis(2));
            match self.steps.pop_front() {
                Some(Ok(frame)) => Ok(frame),
                Some(Err(reason)) => Err(SourceError::Camera(reason)),
                None => Ok(None),
            }
        }
    }

    fn wait_for(
        grabber: &LatestFrameGrabber,
        predicate: impl Fn(&CaptureStatus) -> bool,
    ) -> CaptureStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = grabber.status();
            if predicate(&status) || Instant::now() > deadline {
                return status;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn fast_config() -> GrabberConfig {
        GrabberConfig {
            reconnect: ReconnectPolicy {
                max_attempts: Some(3),
                initial_delay: Duration::from_millis(10),
                max_delay: Duration::from_millis(40),
            },
            warmup: Duration::from_secs(2),
            first_frame_timeout: Duration::from_millis(400),
            stall_timeout: Duration::from_millis(400),
        }
    }

    /// A device that never delivers: `next_frame` blocks until interrupted.
    struct Silent {
        woken: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }

    impl Silent {
        fn new() -> Self {
            Self {
                woken: Arc::new((Mutex::new(false), std::sync::Condvar::new())),
            }
        }
    }

    impl FrameSource for Silent {
        fn interrupt_handle(&self) -> Option<Interrupt> {
            let woken = Arc::clone(&self.woken);
            Some(Arc::new(move || {
                let (flag, cv) = &*woken;
                *flag.lock().unwrap() = true;
                cv.notify_all();
            }))
        }
        fn describe(&self) -> String {
            String::from("silent")
        }
        fn size(&self) -> Size {
            Size::new(64, 36)
        }
        fn fps(&self) -> f64 {
            30.0
        }
        fn next_frame(&mut self) -> Result<Option<Frame>, SourceError> {
            let (flag, cv) = &*self.woken;
            let mut woken = flag.lock().unwrap();
            while !*woken {
                woken = cv.wait(woken).unwrap();
            }
            Ok(None)
        }
    }

    #[test]
    fn stop_does_not_hang_on_a_device_that_never_delivers() {
        let config = GrabberConfig {
            first_frame_timeout: Duration::from_secs(60),
            ..fast_config()
        };
        let opener: SourceOpener = Box::new(|| Ok(Box::new(Silent::new()) as Box<dyn FrameSource>));
        let grabber = LatestFrameGrabber::start(opener, config);
        let status = wait_for(&grabber, |s| matches!(s, CaptureStatus::WarmingUp { .. }));
        assert!(
            matches!(status, CaptureStatus::WarmingUp { .. }),
            "{status:?}"
        );
        let started = Instant::now();
        grabber.stop();
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_silent_device_is_restarted_until_it_delivers() {
        let opens = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&opens);
        let opener: SourceOpener = Box::new(move || {
            // The first two connections never deliver (camera access not granted yet).
            if counter.fetch_add(1, Ordering::Relaxed) < 2 {
                Ok(Box::new(Silent::new()) as Box<dyn FrameSource>)
            } else {
                struct Live(u64);
                impl FrameSource for Live {
                    fn describe(&self) -> String {
                        String::from("live")
                    }
                    fn size(&self) -> Size {
                        Size::new(64, 36)
                    }
                    fn fps(&self) -> f64 {
                        30.0
                    }
                    fn next_frame(&mut self) -> Result<Option<Frame>, SourceError> {
                        thread::sleep(Duration::from_millis(5));
                        self.0 += 1;
                        Ok(Some(textured(self.0)))
                    }
                }
                Ok(Box::new(Live(0)) as Box<dyn FrameSource>)
            }
        });
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !matches!(grabber.status(), CaptureStatus::Live { .. }) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            matches!(grabber.status(), CaptureStatus::Live { .. }),
            "{:?}",
            grabber.status()
        );
        assert_eq!(opens.load(Ordering::Relaxed), 3);
        grabber.stop();
    }

    #[test]
    fn publishes_frames_and_skips_warmup_blanks() {
        let opener: SourceOpener = Box::new(|| {
            let mut steps: VecDeque<_> = (0..3).map(|_| Ok(Some(blank()))).collect();
            steps.extend((0..10).map(|i| Ok(Some(textured(i)))));
            Ok(Box::new(Script { steps }) as Box<dyn FrameSource>)
        });
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        let status = wait_for(&grabber, |s| *s == CaptureStatus::Ended);
        assert_eq!(status, CaptureStatus::Ended);
        let stats = grabber.stats();
        assert_eq!(stats.skipped_warmup.load(Ordering::Relaxed), 3);
        assert_eq!(stats.frames.load(Ordering::Relaxed), 10);
        let latest = grabber.frames().latest().unwrap();
        assert_eq!(latest.seq(), 10);
    }

    #[test]
    fn reconnects_after_drops_with_monotonic_timestamps() {
        let opens = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&opens);
        let opener: SourceOpener = Box::new(move || {
            let n = counter.fetch_add(1, Ordering::Relaxed);
            let mut steps: VecDeque<_> = (0..5).map(|i| Ok(Some(textured(i)))).collect();
            steps.push_back(if n == 0 {
                Err(String::from("USB unplugged"))
            } else {
                Ok(None)
            });
            Ok(Box::new(Script { steps }) as Box<dyn FrameSource>)
        });
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        assert_eq!(
            wait_for(&grabber, |s| *s == CaptureStatus::Ended),
            CaptureStatus::Ended
        );
        assert_eq!(opens.load(Ordering::Relaxed), 2);
        assert_eq!(grabber.stats().reconnects.load(Ordering::Relaxed), 1);
        assert_eq!(
            grabber.frames().latest().unwrap().seq(),
            10,
            "sequence continues across reconnects"
        );
    }

    #[test]
    fn gives_up_after_the_retry_budget_or_permanent_errors() {
        let opener: SourceOpener =
            Box::new(|| Err(SourceError::Camera(String::from("device busy"))));
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        let status = wait_for(&grabber, |s| matches!(s, CaptureStatus::Failed { .. }));
        assert!(
            matches!(status, CaptureStatus::Failed { ref reason } if reason.contains("device busy"))
        );

        let opener: SourceOpener = Box::new(|| {
            Err(SourceError::Media(MediaError::NoVideo(String::from(
                "audio.mp3",
            ))))
        });
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        let status = wait_for(&grabber, |s| matches!(s, CaptureStatus::Failed { .. }));
        assert!(matches!(status, CaptureStatus::Failed { .. }));
        assert_eq!(
            grabber.stats().reconnects.load(Ordering::Relaxed),
            0,
            "permanent errors are not retried"
        );
    }

    #[test]
    fn stop_interrupts_endless_sources() {
        struct Endless(u64);
        impl FrameSource for Endless {
            fn describe(&self) -> String {
                String::from("endless")
            }
            fn size(&self) -> Size {
                Size::new(64, 36)
            }
            fn fps(&self) -> f64 {
                30.0
            }
            fn next_frame(&mut self) -> Result<Option<Frame>, SourceError> {
                thread::sleep(Duration::from_millis(5));
                self.0 += 1;
                Ok(Some(textured(self.0)))
            }
        }
        let opener: SourceOpener = Box::new(|| Ok(Box::new(Endless(0)) as Box<dyn FrameSource>));
        let grabber = LatestFrameGrabber::start(opener, fast_config());
        let status = wait_for(&grabber, |s| matches!(s, CaptureStatus::Live { .. }));
        assert!(matches!(status, CaptureStatus::Live { .. }), "{status:?}");
        let started = Instant::now();
        grabber.stop();
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let policy = ReconnectPolicy {
            max_attempts: None,
            initial_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(4),
        };
        assert_eq!(policy.delay(1), Duration::from_millis(500));
        assert_eq!(policy.delay(2), Duration::from_secs(1));
        assert_eq!(policy.delay(4), Duration::from_secs(4));
        assert_eq!(policy.delay(40), Duration::from_secs(4));
    }

    #[test]
    fn uniform_frames_are_detected() {
        assert!(is_uniform(&blank()));
        assert!(is_uniform(
            &Frame::solid(64, 36, PixelFormat::Bgra8, [30, 120, 200], Duration::ZERO).unwrap()
        ));
        assert!(!is_uniform(&textured(1)));
    }
}
