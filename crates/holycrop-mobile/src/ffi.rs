//! C ABI for the iOS app. `include/holycrop_mobile.h` is the hand-written header; keep both in
//! sync. Every function accepts a null session and then does nothing.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::ptr;
use std::slice;
use std::time::Duration;

use holycrop_core::frame::{Frame, PixelFormat};
use holycrop_core::geometry::{AspectRatio, NormRect, Size};
use holycrop_core::subject::LockStatus;

use crate::session::{Session, analysis_size};

/// Most people reported to the overlay.
pub const MAX_PEOPLE: usize = 16;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HcRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HcPerson {
    pub id: u64,
    pub rect: HcRect,
    pub is_target: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HcSnapshot {
    /// 0 idle, 1 locked, 2 searching, 3 fallback.
    pub status: i32,
    pub inference_ms: f32,
    pub missed_taps: u64,
    pub ai_ok: bool,
    pub people_count: u32,
    pub people: [HcPerson; MAX_PEOPLE],
}

impl From<NormRect> for HcRect {
    fn from(r: NormRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        }
    }
}

pub(crate) fn status_code(status: LockStatus) -> i32 {
    match status {
        LockStatus::Idle => 0,
        LockStatus::Locked => 1,
        LockStatus::Searching => 2,
        LockStatus::Fallback => 3,
    }
}

/// 0 = 9:16, 1 = 4:5, 2 = 1:1.
pub(crate) fn aspect_from(code: i32) -> AspectRatio {
    match code {
        1 => AspectRatio::Portrait4x5,
        2 => AspectRatio::Square,
        _ => AspectRatio::Portrait9x16,
    }
}

pub(crate) fn seconds(pts: f64) -> Duration {
    Duration::try_from_secs_f64(pts).unwrap_or(Duration::ZERO)
}

/// Copies `height` rows of `width` RGBA/BGRA pixels, dropping row padding.
pub(crate) fn packed(data: &[u8], width: usize, height: usize, stride: usize) -> Option<Vec<u8>> {
    let row = width.checked_mul(4)?;
    if row == 0 || height == 0 || stride < row {
        return None;
    }
    let needed = stride.checked_mul(height - 1)?.checked_add(row)?;
    let data = data.get(..needed)?;
    if stride == row {
        return Some(data.to_vec());
    }
    let mut out = Vec::with_capacity(row * height);
    for line in data.chunks(stride) {
        out.extend_from_slice(line.get(..row)?);
    }
    Some(out)
}

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::default();
}

fn remember_error(err: &dyn std::fmt::Display) {
    let text = CString::new(err.to_string().replace('\0', " ")).unwrap_or_default();
    LAST_ERROR.with(|slot| *slot.borrow_mut() = text);
}

fn outcome<E: std::fmt::Display>(result: Result<(), E>) -> bool {
    match result {
        Ok(()) => true,
        Err(err) => {
            remember_error(&err);
            false
        }
    }
}

/// # Safety
/// `session` must be null or a live pointer from [`hc_session_new`] / [`hc_session_fork`].
unsafe fn get<'a>(session: *const Session) -> Option<&'a Session> {
    // SAFETY: guaranteed by the caller; `Session` is `Sync`, so shared references from several
    // threads are fine.
    unsafe { session.as_ref() }
}

/// Description of the last failure on the calling thread; valid until its next failure.
#[unsafe(no_mangle)]
pub extern "C" fn hc_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

/// Creates a session storing its model under `data_dir` (UTF-8). Null on failure.
///
/// # Safety
/// `data_dir` must be null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_session_new(data_dir: *const c_char) -> *mut Session {
    if data_dir.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: non-null and NUL-terminated per the contract above.
    let dir = unsafe { CStr::from_ptr(data_dir) }.to_string_lossy();
    match Session::new(Path::new(dir.as_ref())) {
        Ok(session) => Box::into_raw(Box::new(session)),
        Err(err) => {
            remember_error(&err);
            ptr::null_mut()
        }
    }
}

/// A new session for exporting the clip open in `session`. Null if `session` is null.
///
/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_session_fork(session: *const Session) -> *mut Session {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.map_or(ptr::null_mut(), |s| {
        Box::into_raw(Box::new(s.fork_for_export()))
    })
}

/// # Safety
/// `session` must be null or an owned pointer that no other thread uses any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_session_free(session: *mut Session) {
    if !session.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` and ownership returns here.
        drop(unsafe { Box::from_raw(session) });
    }
}

/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_model_installed(session: *const Session) -> bool {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.is_some_and(Session::is_model_installed)
}

/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_model_bytes(session: *const Session) -> u64 {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.map_or(0, Session::model_bytes)
}

/// Downloads the model, calling `progress(context, bytes_so_far)` on this thread. Blocks.
///
/// # Safety
/// See [`get`]; `context` must stay valid for `progress` until this returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_model_download(
    session: *const Session,
    progress: Option<extern "C" fn(*mut c_void, u64)>,
    context: *mut c_void,
) -> bool {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.is_some_and(|s| {
        outcome(s.download_model(|done| {
            if let Some(progress) = progress {
                progress(context, done);
            }
        }))
    })
}

/// Loads the installed model into the running session. Blocks.
///
/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_model_load(session: *const Session) -> bool {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.is_some_and(|s| outcome(s.load_model()))
}

/// Size to scale a `width`×`height` picture to for [`hc_analyze`].
///
/// # Safety
/// `out_width` and `out_height` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_analysis_size(
    width: u32,
    height: u32,
    out_width: *mut u32,
    out_height: *mut u32,
) {
    let size = analysis_size(Size::new(width, height));
    // SAFETY: null or writable per the contract above.
    unsafe {
        if let Some(w) = out_width.as_mut() {
            *w = size.width;
        }
        if let Some(h) = out_height.as_mut() {
            *h = size.height;
        }
    }
}

/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_wants_frame(session: *const Session, pts: f64) -> bool {
    // SAFETY: forwarded contract.
    unsafe { get(session) }.is_some_and(|s| s.wants_frame(seconds(pts)))
}

/// Analyses a BGRA picture of the size given by [`hc_analysis_size`]. Runs the AI on this thread.
///
/// # Safety
/// See [`get`]; `data` must point at `stride * height` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_analyze(
    session: *const Session,
    data: *const u8,
    width: u32,
    height: u32,
    stride: usize,
    pts: f64,
) -> bool {
    let (w, h) = (width as usize, height as usize);
    // SAFETY: forwarded contract.
    let Some(session) = (unsafe { get(session) }) else {
        return false;
    };
    let Some(len) = stride
        .checked_mul(h)
        .filter(|len| !data.is_null() && isize::try_from(*len).is_ok())
    else {
        return false;
    };
    // SAFETY: `data` is non-null and covers `stride * height` bytes per the contract above.
    let pixels = unsafe { slice::from_raw_parts(data, len) };
    let Some(pixels) = packed(pixels, w, h, stride) else {
        return false;
    };
    match Frame::new(width, height, PixelFormat::Bgra8, pixels, seconds(pts)) {
        Ok(frame) => outcome(session.analyze(&frame)),
        Err(err) => outcome(Err(err)),
    }
}

/// Crop for the `width`×`height` picture shown at `pts`, normalized. Never waits for the AI.
///
/// # Safety
/// See [`get`]; `out` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_viewport(
    session: *const Session,
    width: u32,
    height: u32,
    pts: f64,
    out: *mut HcRect,
) -> bool {
    // SAFETY: forwarded contract; `out` is null or writable.
    let (Some(session), Some(out)) = (unsafe { get(session) }, unsafe { out.as_mut() }) else {
        return false;
    };
    outcome(
        session
            .viewport(Size::new(width, height), seconds(pts))
            .map(|rect| *out = rect.into()),
    )
}

/// # Safety
/// See [`get`]; `out` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_snapshot(session: *const Session, out: *mut HcSnapshot) {
    // SAFETY: forwarded contract; `out` is null or writable.
    let (Some(session), Some(out)) = (unsafe { get(session) }, unsafe { out.as_mut() }) else {
        return;
    };
    let snapshot = session.snapshot();
    *out = HcSnapshot {
        status: status_code(snapshot.status),
        inference_ms: snapshot.inference_ms,
        missed_taps: snapshot.missed_taps,
        ai_ok: snapshot.ai_ok,
        ..HcSnapshot::default()
    };
    for (slot, person) in out.people.iter_mut().zip(&snapshot.people) {
        *slot = HcPerson {
            id: person.id,
            rect: person.rect.into(),
            is_target: person.is_target,
        };
        out.people_count += 1;
    }
}

/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_tap(session: *const Session, x: f64, y: f64) {
    // SAFETY: forwarded contract.
    if let Some(s) = unsafe { get(session) } {
        s.tap(x, y);
    }
}

/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_follow_auto(session: *const Session) {
    // SAFETY: forwarded contract.
    if let Some(s) = unsafe { get(session) } {
        s.follow_auto();
    }
}

/// `aspect`: 0 = 9:16, 1 = 4:5, 2 = 1:1. `zoom`: 1.0 = widest crop.
///
/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_set_framing(session: *const Session, aspect: i32, zoom: f64) {
    // SAFETY: forwarded contract.
    if let Some(s) = unsafe { get(session) } {
        s.set_aspect(aspect_from(aspect));
        s.set_zoom(zoom);
    }
}

/// Starts over for a new source; `clip` remembers taps with their position in the video.
///
/// # Safety
/// See [`get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_reset(session: *const Session, clip: bool) {
    // SAFETY: forwarded contract.
    if let Some(s) = unsafe { get(session) } {
        s.reset(clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_padding_is_dropped_and_short_buffers_rejected() {
        let padded: Vec<u8> = (0..24).collect(); // 2×2 pixels, 12 bytes per row
        let packed_rows = packed(&padded, 2, 2, 12).unwrap();
        assert_eq!(
            packed_rows,
            [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        assert!(packed(&padded[..16], 2, 2, 12).is_none());
        assert!(packed(&padded, 2, 2, 7).is_none());
        assert!(packed(&padded, 0, 2, 12).is_none());
    }

    #[test]
    fn null_sessions_are_harmless() {
        // SAFETY: null is explicitly allowed everywhere.
        unsafe {
            assert!(!hc_model_installed(ptr::null()));
            assert!(!hc_analyze(ptr::null(), ptr::null(), 2, 2, 8, 0.0));
            hc_tap(ptr::null(), 0.5, 0.5);
            hc_session_free(ptr::null_mut());
            assert!(hc_session_new(ptr::null()).is_null());
        }
    }
}
