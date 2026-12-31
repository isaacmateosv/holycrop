//! Holy Crop on phones.
//!
//! The phone's own frameworks capture, crop, preview and encode video on the GPU. This crate
//! decides *where* to crop: the app hands it small copies of the frames
//! ([`Session::analyze`]) and asks for the crop rectangle of every frame it draws
//! ([`Session::viewport`]). Both sides work in normalized `0.0..=1.0` coordinates.
//!
//! * [`session`] — the safe engine wrapper, shared by both platforms and unit tested here.
//! * [`ffi`] — C ABI used by the iOS app (`include/holycrop_mobile.h`).
//! * `jni` — the same calls for the Android app (`com.holycrop.mobile.Engine`).

pub mod ffi;
#[cfg(target_os = "android")]
mod jni;
pub mod session;

pub use session::{Session, SessionError, Snapshot};
