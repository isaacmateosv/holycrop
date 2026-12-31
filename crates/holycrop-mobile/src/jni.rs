//! JNI bindings for `com.holycrop.mobile.Engine`. Handles are `Box<Session>` pointers; Kotlin
//! passes 0 for "no session" and frees each handle exactly once, after its threads have stopped.

use std::path::Path;
use std::slice;

use holycrop_core::frame::{Frame, PixelFormat};
use holycrop_core::geometry::Size;
use jni::JNIEnv;
use jni::objects::{JByteBuffer, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jdouble, jdoubleArray, jint, jintArray, jlong, jstring};

use crate::ffi::{aspect_from, packed, seconds, status_code};
use crate::session::{Session, analysis_size};

/// Numbers before the people in `nativeSnapshot`'s array, and per person after them.
const HEADER: usize = 4;
const PER_PERSON: usize = 6;

fn get<'a>(handle: jlong) -> Option<&'a Session> {
    // SAFETY: a non-zero handle is a live `Box<Session>` pointer (see the module docs), and
    // `Session` is `Sync`.
    unsafe { (handle as *const Session).as_ref() }
}

fn size(width: jint, height: jint) -> Size {
    Size::new(
        u32::try_from(width).unwrap_or(0),
        u32::try_from(height).unwrap_or(0),
    )
}

/// `null` on success, else the error text.
fn report<E: std::fmt::Display>(env: &mut JNIEnv<'_>, result: Result<(), E>) -> jstring {
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(err) => env
            .new_string(err.to_string())
            .map_or(std::ptr::null_mut(), JString::into_raw),
    }
}

fn doubles(env: &mut JNIEnv<'_>, values: &[f64]) -> jdoubleArray {
    let Ok(len) = i32::try_from(values.len()) else {
        return std::ptr::null_mut();
    };
    match env.new_double_array(len) {
        Ok(array) if env.set_double_array_region(&array, 0, values).is_ok() => array.into_raw(),
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeNew(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    data_dir: JString<'_>,
) -> jlong {
    let Ok(dir) = env.get_string(&data_dir).map(String::from) else {
        return 0;
    };
    Session::new(Path::new(&dir)).map_or(0, |s| Box::into_raw(Box::new(s)) as jlong)
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeFork(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jlong {
    get(handle).map_or(0, |s| Box::into_raw(Box::new(s.fork_for_export())) as jlong)
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeFree(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: the handle came from `Box::into_raw` and Kotlin frees it once.
        drop(unsafe { Box::from_raw(handle as *mut Session) });
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeModelInstalled(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jboolean {
    get(handle).is_some_and(Session::is_model_installed).into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeModelBytes(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jlong {
    get(handle).map_or(0, |s| s.model_bytes() as jlong)
}

/// `progress` implements `Engine.Progress`; returns null or an error text.
#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeModelDownload(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    progress: JObject<'_>,
) -> jstring {
    let Some(session) = get(handle) else {
        return std::ptr::null_mut();
    };
    let result = session.download_model(|done| {
        let value = JValue::Long(done as jlong);
        if env
            .call_method(&progress, "onProgress", "(J)V", &[value])
            .is_err()
        {
            let _ = env.exception_clear();
        }
    });
    report(&mut env, result)
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeModelLoad(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    match get(handle) {
        Some(session) => {
            let result = session.load_model();
            report(&mut env, result)
        }
        None => std::ptr::null_mut(),
    }
}

/// `[width, height]` to scale a picture to for `nativeAnalyze`.
#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeAnalysisSize(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
) -> jintArray {
    let s = analysis_size(size(width, height));
    match env.new_int_array(2) {
        Ok(array)
            if env
                .set_int_array_region(&array, 0, &[s.width as jint, s.height as jint])
                .is_ok() =>
        {
            array.into_raw()
        }
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeWantsFrame(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    pts: jdouble,
) -> jboolean {
    get(handle)
        .is_some_and(|s| s.wants_frame(seconds(pts)))
        .into()
}

/// Analyses tightly packed RGBA pixels in a direct buffer; returns null or an error text.
#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeAnalyze(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    rgba: JByteBuffer<'_>,
    width: jint,
    height: jint,
    pts: jdouble,
) -> jstring {
    let Some(session) = get(handle) else {
        return std::ptr::null_mut();
    };
    let (Ok(data), Ok(len)) = (
        env.get_direct_buffer_address(&rgba),
        env.get_direct_buffer_capacity(&rgba),
    ) else {
        return report(&mut env, Err("the picture is not in a direct buffer"));
    };
    let size = size(width, height);
    // SAFETY: JNI returned a non-null address valid for `len` bytes; Kotlin does not write to
    // the buffer while this call runs.
    let pixels = unsafe { slice::from_raw_parts(data, len) };
    let (w, h) = (size.width as usize, size.height as usize);
    let Some(pixels) = packed(pixels, w, h, w * 4) else {
        return report(&mut env, Err("the picture buffer is too small"));
    };
    let result = Frame::new(
        size.width,
        size.height,
        PixelFormat::Rgba8,
        pixels,
        seconds(pts),
    )
    .map_err(|err| err.to_string())
    .and_then(|frame| session.analyze(&frame).map_err(|err| err.to_string()));
    report(&mut env, result)
}

/// `[x, y, w, h]`, normalized, or null.
#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeViewport(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    width: jint,
    height: jint,
    pts: jdouble,
) -> jdoubleArray {
    match get(handle).map(|s| s.viewport(size(width, height), seconds(pts))) {
        Some(Ok(r)) => doubles(&mut env, &[r.x, r.y, r.w, r.h]),
        _ => std::ptr::null_mut(),
    }
}

/// `[status, inferenceMs, missedTaps, aiOk, (id, x, y, w, h, isTarget)*]`.
#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeSnapshot(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jdoubleArray {
    let Some(session) = get(handle) else {
        return std::ptr::null_mut();
    };
    let s = session.snapshot();
    let mut values = Vec::with_capacity(HEADER + s.people.len() * PER_PERSON);
    values.extend([
        f64::from(status_code(s.status)),
        f64::from(s.inference_ms),
        s.missed_taps as f64,
        f64::from(u8::from(s.ai_ok)),
    ]);
    for p in &s.people {
        values.extend([
            p.id as f64,
            p.rect.x,
            p.rect.y,
            p.rect.w,
            p.rect.h,
            f64::from(u8::from(p.is_target)),
        ]);
    }
    doubles(&mut env, &values)
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeTap(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    x: jdouble,
    y: jdouble,
) {
    if let Some(s) = get(handle) {
        s.tap(x, y);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeFollowAuto(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    if let Some(s) = get(handle) {
        s.follow_auto();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeSetFraming(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    aspect: jint,
    zoom: jdouble,
) {
    if let Some(s) = get(handle) {
        s.set_aspect(aspect_from(aspect));
        s.set_zoom(zoom);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_holycrop_mobile_Engine_nativeReset(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    clip: jboolean,
) {
    if let Some(s) = get(handle) {
        s.reset(clip != 0);
    }
}
