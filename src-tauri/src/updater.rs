//! Cross-platform signed in-app updater backed by `tauri-plugin-updater`.
//!
//! Checks `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json`,
//! verifies Ed25519 signatures before writing anything to disk, emits live progress events
//! (`nimble://update-progress`), and restarts Nimble into the newly installed version.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_updater::UpdaterExt;

#[derive(Default)]
pub struct UpdaterState {
    pub pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub phase: &'static str,
    pub downloaded: u64,
    pub total: Option<u64>,
}

pub async fn check_for_update(app: &AppHandle<Wry>) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|err| format!("Updater is unavailable: {err}"))?;

    match updater.check().await {
        Ok(Some(update)) => {
            let info = UpdateInfo {
                available: true,
                current_version: update.current_version.clone(),
                version: Some(update.version.clone()),
                notes: update.body.clone(),
            };
            let state = app.state::<UpdaterState>();
            *state
                .pending_update
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(update);
            Ok(info)
        }
        Ok(None) => {
            let state = app.state::<UpdaterState>();
            *state
                .pending_update
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            Ok(UpdateInfo {
                available: false,
                current_version,
                version: None,
                notes: None,
            })
        }
        Err(err) => Err(format!("Could not check for updates: {err}")),
    }
}

pub async fn install_pending_update(app: AppHandle<Wry>) -> Result<(), String> {
    let cached = app
        .state::<UpdaterState>()
        .pending_update
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();

    let update = match cached {
        Some(u) => u,
        None => {
            let updater = app
                .updater()
                .map_err(|err| format!("Updater is unavailable: {err}"))?;
            updater
                .check()
                .await
                .map_err(|err| format!("Could not check for updates: {err}"))?
                .ok_or_else(|| "Nimble is already up to date.".to_owned())?
        }
    };

    let mut downloaded: u64 = 0;
    let mut last_emitted_bucket: u64 = 0;
    let progress_app = app.clone();
    let finish_app = app.clone();

    let bytes = update
        .download(
            move |chunk_len, content_length| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let bucket = downloaded / (64 * 1024);
                if bucket != last_emitted_bucket
                    || content_length.is_some_and(|total| downloaded >= total)
                {
                    last_emitted_bucket = bucket;
                    let _ = progress_app.emit(
                        "nimble://update-progress",
                        UpdateProgress {
                            phase: "downloading",
                            downloaded,
                            total: content_length,
                        },
                    );
                }
            },
            move || {
                let _ = finish_app.emit(
                    "nimble://update-progress",
                    UpdateProgress {
                        phase: "installing",
                        downloaded: 0,
                        total: None,
                    },
                );
            },
        )
        .await
        .map_err(|err| format!("Update download failed: {err}"))?;

    // Persist session & browser state before replacing the binary or running NSIS.
    crate::persist_state_before_exit(&app);

    if let Err(err) = update.install(bytes) {
        return Err(format!("Update installation failed: {err}"));
    }

    // On Windows, `update.install` exits after launching the passive NSIS installer.
    // On macOS and Linux, restart directly into the newly installed binary.
    app.restart();
}
