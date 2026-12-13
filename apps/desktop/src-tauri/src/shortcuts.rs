//! Optional system-wide cast cues: Control+Option+1…6 (Ctrl+Alt on Windows and Linux) switch
//! the cast member on screen while another app, such as OBS, is in front. Off by default
//! because global shortcuts take those key combinations away from every other app.

use holycrop_core::cast::MAX_CAST;
use holycrop_core::live::LiveCommand;
use holycrop_core::subject::LockCommand;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutEvent, ShortcutState,
};

use crate::state::{AppState, lock};

const DIGITS: [Code; MAX_CAST] = [
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
    Code::Digit6,
];

fn shortcuts() -> impl Iterator<Item = (u8, Shortcut)> {
    DIGITS.iter().zip(1u8..).map(|(&code, slot)| {
        (
            slot,
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), code),
        )
    })
}

/// The plugin, with the handler that turns a shortcut into a cast cue.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(
            |app: &AppHandle<R>, pressed: &Shortcut, event: ShortcutEvent| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                let Some(slot) = shortcuts()
                    .find(|(_, shortcut)| shortcut == pressed)
                    .map(|(slot, _)| slot)
                else {
                    return;
                };
                let state = app.state::<AppState>();
                if let Some(session) = lock(&state.live).as_ref() {
                    tracing::debug!(slot, "global cast cue");
                    session
                        .pipeline
                        .send(LiveCommand::Lock(LockCommand::CastCue { slot }));
                }
            },
        )
        .build()
}

/// Registers or releases the shortcuts to match the setting.
pub fn apply<R: Runtime>(app: &AppHandle<R>, enabled: bool) {
    let manager = app.global_shortcut();
    for (slot, shortcut) in shortcuts() {
        let registered = manager.is_registered(shortcut);
        let result = match (enabled, registered) {
            (true, false) => manager.register(shortcut),
            (false, true) => manager.unregister(shortcut),
            _ => Ok(()),
        };
        if let Err(err) = result {
            tracing::warn!(slot, error = %err, "could not change a global cast shortcut");
        }
    }
}
