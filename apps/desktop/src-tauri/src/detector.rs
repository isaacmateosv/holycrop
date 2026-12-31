//! Keeps a running session's detector in step with the profile: a model that is downloaded,
//! imported or selected while the preview runs is loaded in the background and swapped in.

use std::sync::{Arc, Mutex};
use std::thread;

use holycrop_core::detect::{DetectorSettings, ExecutionProvider};
use holycrop_core::live::LivePipeline;
use holycrop_core::models::{ModelStore, create_detector};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::state::{AppState, lock};

/// What a loaded detector depends on. `installed` matters because a missing model falls back to
/// fixed framing under the same id.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DetectorKey {
    model: String,
    provider: ExecutionProvider,
    installed: bool,
}

/// The detector a live session runs, and the one it was last asked to run.
#[derive(Debug)]
pub struct DetectorSync {
    wanted: Mutex<DetectorKey>,
    /// Held while loading, so loads never overlap.
    loaded: Mutex<DetectorKey>,
}

impl DetectorKey {
    fn new(settings: &DetectorSettings, store: &ModelStore) -> Self {
        Self {
            model: settings.model.clone(),
            provider: settings.execution_provider,
            installed: store.is_installed(&settings.model),
        }
    }
}

impl DetectorSync {
    /// Call before creating the detector: a model installed in between is then picked up by the
    /// next [`sync_detector`].
    pub fn new(settings: &DetectorSettings, store: &ModelStore) -> Self {
        let key = DetectorKey::new(settings, store);
        Self {
            wanted: Mutex::new(key.clone()),
            loaded: Mutex::new(key),
        }
    }
}

/// Reloads the running session's detector if the profile's model, its hardware or its
/// installation changed. Returns at once; failures reach the UI as `model://error`.
pub fn sync_detector<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let Some((pipeline, sync)) = lock(&state.live)
        .as_ref()
        .map(|s| (Arc::downgrade(&s.pipeline), Arc::clone(&s.detector)))
    else {
        return;
    };
    let settings = lock(&state.profile).detector.clone();
    let store = match state.models() {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(error = %err, "cannot open the model store");
            return;
        }
    };
    let key = DetectorKey::new(&settings, &store);
    {
        let mut wanted = lock(&sync.wanted);
        if *wanted == key {
            return;
        }
        *wanted = key.clone();
    }
    let app = app.clone();
    let spawned = thread::Builder::new()
        .name(String::from("holycrop-model-load"))
        .spawn(move || {
            let mut loaded = lock(&sync.loaded);
            // A newer request replaced this one, or the session already runs this detector.
            if *lock(&sync.wanted) != key || *loaded == key {
                return;
            }
            match create_detector(&settings, &store) {
                Ok(detector) => {
                    // Weak: loading must not keep a stopped session (and its camera) open.
                    if let Some(pipeline) = pipeline.upgrade() {
                        LivePipeline::replace_detector(&pipeline, detector);
                        *loaded = key;
                    }
                }
                Err(err) => {
                    tracing::error!(error = %err, model = %key.model, "detector not loaded");
                    let mut wanted = lock(&sync.wanted);
                    if *wanted == key {
                        // Lets the same choice be tried again.
                        *wanted = loaded.clone();
                    }
                    let _ = app.emit("model://error", err.to_string());
                }
            }
        });
    if let Err(err) = spawned {
        tracing::error!(error = %err, "could not start the model loader");
    }
}
