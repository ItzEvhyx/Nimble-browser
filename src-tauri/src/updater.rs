//! Cross-platform signed in-app updater backed by `tauri-plugin-updater` 2.14.1.
//!
//! Fetches `https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json`
//! and its detached base64 minisign signature `latest.json.sig` over bounded HTTPS-only
//! requests (including redirects), cryptographically authenticates the raw manifest bytes
//! before parsing, enforces expiry, monotonic release sequence + digest pinning, version
//! downgrade protection, rollout gating, kill-switch pause, approval re-verification at
//! install time, and version-bound payload signature verification via `restore_update`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use reqwest::header::{ACCEPT, CACHE_CONTROL};
use reqwest::redirect::Policy as RedirectPolicy;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, Runtime, Wry};
use tauri_plugin_updater::{RemoteRelease, RemoteReleaseInner, Update, Updater, UpdaterExt};
use url::Url;

const EXPECTED_GITHUB_HOST: &str = "github.com";
const EXPECTED_GITHUB_OWNER: &str = "ItzEvhyx";
const EXPECTED_GITHUB_REPO: &str = "Nimble-browser";
const MANIFEST_FILENAME: &str = "latest.json";
const MANIFEST_SIG_FILENAME: &str = "latest.json.sig";

const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_SIGNATURE_BYTES: usize = 16 * 1024;
const MAX_REDIRECTS: usize = 5;
const FETCH_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const PAYLOAD_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const UPDATER_USER_AGENT: &str = "Nimble-Updater";

const STATE_FILE_NAME: &str = "updater-state.json";
const STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Default)]
pub struct UpdaterState {
    in_progress: AtomicBool,
    pending_offer: Mutex<Option<ApprovedOffer>>,
}

struct OperationGuard<'a>(&'a AtomicBool);

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl UpdaterState {
    fn try_begin_operation(&self) -> Result<OperationGuard<'_>, String> {
        self.in_progress
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| OperationGuard(&self.in_progress))
            .map_err(|_| "An update check or installation is already in progress.".to_owned())
    }

    fn set_pending_offer(&self, offer: Option<ApprovedOffer>) {
        *self
            .pending_offer
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = offer;
    }

    fn snapshot_pending_offer(&self) -> Option<ApprovedOffer> {
        self.pending_offer
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ApprovedOffer {
    version: Version,
    sequence: u64,
    manifest_sha256: String,
    target: String,
    download_url: Url,
    package_signature: String,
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUpdaterPluginConfig {
    pubkey: String,
    #[serde(default)]
    endpoints: Vec<String>,
    #[serde(default, alias = "require-signed-version")]
    require_signed_version: bool,
    #[serde(default, alias = "allow-downgrades")]
    allow_downgrades: bool,
    #[serde(default, alias = "dangerous-insecure-transport-protocol")]
    dangerous_insecure_transport_protocol: bool,
    #[serde(default, alias = "dangerous-accept-invalid-certs")]
    dangerous_accept_invalid_certs: bool,
    #[serde(default, alias = "dangerous-accept-invalid-hostnames")]
    dangerous_accept_invalid_hostnames: bool,
}

#[derive(Debug, Clone)]
struct ValidatedPluginConfig {
    pubkey: String,
    manifest_url: Url,
    signature_url: Url,
}

#[derive(Debug, Clone, Deserialize)]
struct RawSignedManifest {
    version: String,
    pub_date: String,
    notes: String,
    platforms: HashMap<String, RawManifestPlatform>,
    sequence: u64,
    expires: u64,
    rollout: u8,
    paused: bool,
    #[serde(default, alias = "disabledExtensions")]
    disabled_extensions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawManifestPlatform {
    url: String,
    signature: String,
}

#[derive(Debug, Clone)]
struct ValidatedManifest {
    version: Version,
    sequence: u64,
    expires: u64,
    rollout: u8,
    paused: bool,
    disabled_extensions: Vec<String>,
    manifest_sha256: String,
    raw_json: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PersistedUpdaterState {
    schema_version: u32,
    rollout_bucket: u8,
    last_accepted_sequence: Option<u64>,
    last_accepted_manifest_sha256: Option<String>,
    last_accepted_version: Option<String>,
    #[serde(default)]
    disabled_extensions: Vec<String>,
}

/// Reads the persisted, cryptographically authenticated remote extension kill-switch list
/// (`disabled_extensions`) from `updater-state.json` under `app_data_dir`.
/// Returns an empty list if no signed manifest has been recorded yet.
pub fn load_disabled_extensions(app_data_dir: &Path) -> Vec<String> {
    let path = app_data_dir.join(STATE_FILE_NAME);
    let Ok(bytes) = fs::read(&path) else {
        return Vec::new();
    };
    let Ok(state) = serde_json::from_slice::<PersistedUpdaterState>(&bytes) else {
        return Vec::new();
    };
    if validate_persisted_state(&state).is_err() {
        return Vec::new();
    }
    state.disabled_extensions
}

struct RestoredOffer {
    update: Update,
    approved: ApprovedOffer,
}

enum UpdateDecision {
    Available(Box<RestoredOffer>),
    SameVersion,
    Paused,
    RolloutDeferred,
}

pub async fn check_for_update(app: &AppHandle<Wry>) -> Result<UpdateInfo, String> {
    let state = app.state::<UpdaterState>();
    let _guard = state.try_begin_operation()?;

    let current_version_str = app.package_info().version.to_string();
    let current_version = app.package_info().version.clone();
    let config = validate_plugin_config_from_app(app)?;
    let state_path = updater_state_path(app)?;
    let client = build_metadata_http_client()?;

    let result = async {
        let (manifest_bytes, sig_bytes) =
            fetch_signed_manifest_pair(&client, &config.manifest_url, &config.signature_url)
                .await?;
        let updater = build_hardened_updater(app, &config)?;
        let now_unix_secs = current_unix_secs()?;

        evaluate_signed_manifest(
            &manifest_bytes,
            &sig_bytes,
            &config.pubkey,
            &current_version,
            now_unix_secs,
            &state_path,
            &updater,
        )
    }
    .await;

    match result {
        Ok(UpdateDecision::Available(offer)) => {
            if let Some(app_data_dir) = state_path.parent() {
                let disabled = load_disabled_extensions(app_data_dir);
                let _ = app.emit("nimble://extensions-killswitch-updated", disabled);
            }
            let info = UpdateInfo {
                available: true,
                current_version: offer.update.current_version.clone(),
                version: Some(offer.update.version.clone()),
                notes: offer.update.body.clone(),
            };
            state.set_pending_offer(Some(offer.approved));
            Ok(info)
        }
        Ok(
            UpdateDecision::SameVersion | UpdateDecision::Paused | UpdateDecision::RolloutDeferred,
        ) => {
            if let Some(app_data_dir) = state_path.parent() {
                let disabled = load_disabled_extensions(app_data_dir);
                let _ = app.emit("nimble://extensions-killswitch-updated", disabled);
            }
            state.set_pending_offer(None);
            Ok(UpdateInfo {
                available: false,
                current_version: current_version_str,
                version: None,
                notes: None,
            })
        }
        Err(err) => {
            state.set_pending_offer(None);
            Err(format!("Could not check for updates: {err}"))
        }
    }
}

pub async fn install_pending_update(app: AppHandle<Wry>) -> Result<(), String> {
    let state = app.state::<UpdaterState>();
    let _guard = state.try_begin_operation()?;

    let approved = state.snapshot_pending_offer().ok_or_else(|| {
        "No approved update is pending. Please check for updates first.".to_owned()
    })?;

    let current_version = app.package_info().version.clone();
    let config = validate_plugin_config_from_app(&app)?;
    let state_path = updater_state_path(&app)?;
    let client = build_metadata_http_client()?;

    let refreshed = async {
        let (manifest_bytes, sig_bytes) =
            fetch_signed_manifest_pair(&client, &config.manifest_url, &config.signature_url)
                .await?;
        let updater = build_hardened_updater(&app, &config)?;
        let now_unix_secs = current_unix_secs()?;

        evaluate_signed_manifest(
            &manifest_bytes,
            &sig_bytes,
            &config.pubkey,
            &current_version,
            now_unix_secs,
            &state_path,
            &updater,
        )
    }
    .await;

    let mut update = match refreshed {
        Ok(UpdateDecision::Available(offer)) => {
            if let Err(err) = verify_approval_unchanged(&approved, &offer.approved) {
                state.set_pending_offer(None);
                return Err(err);
            }
            state.set_pending_offer(None);
            offer.update
        }
        Ok(UpdateDecision::Paused) => {
            state.set_pending_offer(None);
            return Err("Update installation cancelled: updates are currently paused.".to_owned());
        }
        Ok(UpdateDecision::SameVersion) => {
            state.set_pending_offer(None);
            return Err("Nimble is already up to date.".to_owned());
        }
        Ok(UpdateDecision::RolloutDeferred) => {
            state.set_pending_offer(None);
            return Err(
                "Update installation cancelled: this release is not enabled for your rollout stage."
                    .to_owned(),
            );
        }
        Err(err) => {
            state.set_pending_offer(None);
            return Err(format!("Could not re-verify update before install: {err}"));
        }
    };

    update.timeout = Some(PAYLOAD_DOWNLOAD_TIMEOUT);

    let mut downloaded: u64 = 0;
    let mut last_emitted_bucket: u64 = 0;
    let progress_app = app.clone();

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
            || {},
        )
        .await
        .map_err(|err| {
            state.set_pending_offer(None);
            format!("Update download failed: {err}")
        })?;

    // The completion callback runs before the updater verifies the payload.
    let _ = app.emit(
        "nimble://update-progress",
        UpdateProgress {
            phase: "installing",
            downloaded: 0,
            total: None,
        },
    );

    // Persist session & browser state before replacing the binary or running NSIS.
    crate::persist_state_before_exit(&app);

    if let Err(err) = update.install(bytes) {
        return Err(format!("Update installation failed: {err}"));
    }

    // On Windows, `update.install` exits after launching the passive NSIS installer.
    // On macOS and Linux, restart directly into the newly installed binary.
    app.restart();
}

#[allow(deprecated)] // `Cargo.toml` and `tauri-plugin-updater` lock rustls with the `ring` crypto provider.
fn ensure_rustls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

fn current_unix_secs() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| "System clock is before Unix epoch; cannot verify update expiry.".to_owned())
}

fn updater_state_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = crate::platform::paths::resolve_app_data_dir(app.path().app_data_dir().ok())?;
    Ok(dir.join(STATE_FILE_NAME))
}

fn validate_plugin_config_from_app<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<ValidatedPluginConfig, String> {
    let raw_value = app
        .config()
        .plugins
        .0
        .get("updater")
        .ok_or_else(|| "Updater plugin configuration is missing.".to_owned())?;
    validate_plugin_config_value(raw_value)
}

fn validate_plugin_config_value(
    raw_value: &serde_json::Value,
) -> Result<ValidatedPluginConfig, String> {
    let cfg: RawUpdaterPluginConfig = serde_json::from_value(raw_value.clone())
        .map_err(|err| format!("Invalid updater plugin configuration: {err}"))?;

    if cfg.dangerous_insecure_transport_protocol
        || cfg.dangerous_accept_invalid_certs
        || cfg.dangerous_accept_invalid_hostnames
        || cfg.allow_downgrades
    {
        return Err("Unsafe updater configuration flags are forbidden.".to_owned());
    }
    if !cfg.require_signed_version {
        return Err("Updater configuration must enforce requireSignedVersion.".to_owned());
    }

    let pubkey = cfg.pubkey.trim().to_owned();
    decode_public_key(&pubkey)?;

    if cfg.endpoints.is_empty() {
        return Err("Updater configuration has no endpoints.".to_owned());
    }

    let mut validated_endpoints = Vec::with_capacity(cfg.endpoints.len());
    for raw_endpoint in &cfg.endpoints {
        let url = Url::parse(raw_endpoint.trim())
            .map_err(|err| format!("Invalid updater endpoint URL: {err}"))?;
        let sig_url = validate_github_manifest_url(&url)?;
        validated_endpoints.push((url, sig_url));
    }

    let (manifest_url, signature_url) = validated_endpoints.into_iter().next().unwrap();
    Ok(ValidatedPluginConfig {
        pubkey,
        manifest_url,
        signature_url,
    })
}

fn build_hardened_updater<R: Runtime>(
    app: &AppHandle<R>,
    config: &ValidatedPluginConfig,
) -> Result<Updater, String> {
    ensure_rustls_provider();
    app.updater_builder()
        .pubkey(config.pubkey.clone())
        .endpoints(vec![config.manifest_url.clone()])
        .map_err(|err| format!("Invalid updater endpoint configuration: {err}"))?
        .configure_client(|client| {
            client
                .https_only(true)
                .user_agent(UPDATER_USER_AGENT)
                .connect_timeout(FETCH_CONNECT_TIMEOUT)
                .timeout(PAYLOAD_DOWNLOAD_TIMEOUT)
                .redirect(build_https_redirect_policy())
        })
        .build()
        .map_err(|err| format!("Updater is unavailable: {err}"))
}

fn build_metadata_http_client() -> Result<reqwest::Client, String> {
    ensure_rustls_provider();
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(UPDATER_USER_AGENT)
        .connect_timeout(FETCH_CONNECT_TIMEOUT)
        .timeout(FETCH_TIMEOUT)
        .redirect(build_https_redirect_policy())
        .build()
        .map_err(|err| format!("Could not initialize HTTPS client: {err}"))
}

fn build_https_redirect_policy() -> RedirectPolicy {
    RedirectPolicy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("Updater request exceeded maximum redirect count");
        }
        match validate_redirect_url(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(reason) => attempt.error(reason),
        }
    })
}

fn validate_redirect_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err(format!(
            "Refused redirect to non-HTTPS URL scheme '{}'",
            url.scheme()
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Refused redirect URL containing embedded credentials".to_owned());
    }
    if url.port().is_some() {
        return Err("Refused redirect URL specifying a non-default port".to_owned());
    }
    let host = match url.host() {
        Some(url::Host::Domain(domain)) if !domain.is_empty() => domain,
        _ => return Err("Refused redirect URL without a valid domain host".to_owned()),
    };
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return Err("Refused redirect URL targeting localhost".to_owned());
    }

    if host.eq_ignore_ascii_case(EXPECTED_GITHUB_HOST) {
        let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
        if segments.len() < 4
            || !segments[0].eq_ignore_ascii_case(EXPECTED_GITHUB_OWNER)
            || !segments[1].eq_ignore_ascii_case(EXPECTED_GITHUB_REPO)
            || segments[2] != "releases"
        {
            return Err("Refused GitHub redirect outside expected repository releases".to_owned());
        }
    } else if !matches!(
        host,
        "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
    ) {
        return Err("Refused redirect outside GitHub release delivery hosts".to_owned());
    }

    Ok(())
}

fn validate_github_manifest_url(url: &Url) -> Result<Url, String> {
    if url.scheme() != "https" {
        return Err("Updater manifest URL must use HTTPS.".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Updater manifest URL must not contain credentials.".to_owned());
    }
    if url.port().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(
            "Updater manifest URL must not contain custom port, query, or fragment.".to_owned(),
        );
    }
    let host = url
        .host_str()
        .ok_or_else(|| "Updater manifest URL is missing host.".to_owned())?;
    if !host.eq_ignore_ascii_case(EXPECTED_GITHUB_HOST) {
        return Err("Updater manifest URL must target github.com.".to_owned());
    }

    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    if segments.len() != 6
        || !segments[0].eq_ignore_ascii_case(EXPECTED_GITHUB_OWNER)
        || !segments[1].eq_ignore_ascii_case(EXPECTED_GITHUB_REPO)
        || segments[2] != "releases"
        || segments[3] != "latest"
        || segments[4] != "download"
        || segments[5] != MANIFEST_FILENAME
    {
        return Err(
            "Updater manifest URL must match expected GitHub latest/download/latest.json path."
                .to_owned(),
        );
    }

    let mut sig_url = url.clone();
    sig_url.set_path(&format!(
        "/{}/{}/releases/latest/download/{}",
        segments[0], segments[1], MANIFEST_SIG_FILENAME
    ));
    Ok(sig_url)
}

fn validate_github_release_asset_url(url: &Url, expected_version: &Version) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Update asset URL must use HTTPS.".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Update asset URL must not contain credentials.".to_owned());
    }
    if url.port().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(
            "Update asset URL must not contain custom port, query, or fragment.".to_owned(),
        );
    }
    let host = url
        .host_str()
        .ok_or_else(|| "Update asset URL is missing host.".to_owned())?;
    if !host.eq_ignore_ascii_case(EXPECTED_GITHUB_HOST) {
        return Err("Update asset URL must target github.com.".to_owned());
    }

    let expected_tag = format!("v{expected_version}");
    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    if segments.len() != 6
        || !segments[0].eq_ignore_ascii_case(EXPECTED_GITHUB_OWNER)
        || !segments[1].eq_ignore_ascii_case(EXPECTED_GITHUB_REPO)
        || segments[2] != "releases"
        || segments[3] != "download"
    {
        return Err(
            "Update asset URL does not match expected GitHub repository release path.".to_owned(),
        );
    }

    if segments[4] != expected_tag {
        return Err(format!(
            "Update asset tag '{}' does not match release version tag '{expected_tag}'.",
            segments[4]
        ));
    }

    let filename = segments[5];
    if filename.is_empty()
        || filename == "."
        || filename == ".."
        || filename.contains("..")
        || filename.contains('/')
        || filename.contains('\\')
        || filename
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
        || filename.to_ascii_lowercase().contains("%2f")
        || filename.to_ascii_lowercase().contains("%5c")
    {
        return Err("Update asset filename is invalid.".to_owned());
    }

    Ok(())
}

async fn fetch_signed_manifest_pair(
    client: &reqwest::Client,
    manifest_url: &Url,
    signature_url: &Url,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let manifest_bytes =
        fetch_bounded_https(client, manifest_url, MAX_MANIFEST_BYTES, "application/json").await?;
    let sig_bytes = fetch_bounded_https(
        client,
        signature_url,
        MAX_SIGNATURE_BYTES,
        "text/plain, application/octet-stream",
    )
    .await
    .map_err(|err| {
        format!("Manifest signature could not be fetched (no unsigned fallback): {err}")
    })?;

    Ok((manifest_bytes, sig_bytes))
}

async fn fetch_bounded_https(
    client: &reqwest::Client,
    url: &Url,
    max_bytes: usize,
    accept: &'static str,
) -> Result<Vec<u8>, String> {
    if url.scheme() != "https" {
        return Err("Refusing non-HTTPS updater request.".to_owned());
    }
    let response = client
        .get(url.clone())
        .header(ACCEPT, accept)
        .header(CACHE_CONTROL, "no-cache")
        .send()
        .await
        .map_err(|err| format!("Network request failed: {err}"))?;

    if response.url().scheme() != "https" {
        return Err("Refusing non-HTTPS final URL after redirect.".to_owned());
    }
    read_bounded_response(response, max_bytes).await
}

async fn read_bounded_response(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let status = response.status();
    if !status.is_success() || status == reqwest::StatusCode::NO_CONTENT {
        return Err(format!("Unexpected HTTP status {status}"));
    }

    if let Some(declared_len) = response.content_length()
        && declared_len > max_bytes as u64
    {
        return Err(format!(
            "Response size ({declared_len} bytes) exceeds maximum limit ({max_bytes} bytes)."
        ));
    }

    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("Failed reading response body: {err}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "Response body exceeded maximum allowed size ({max_bytes} bytes)."
            ));
        }
        body.extend_from_slice(&chunk);
    }

    if body.is_empty() {
        return Err("Response body was empty.".to_owned());
    }
    Ok(body)
}

fn decode_public_key(pubkey_b64: &str) -> Result<PublicKey, String> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|err| format!("Invalid updater public key encoding: {err}"))?;
    let text = std::str::from_utf8(&decoded)
        .map_err(|_| "Updater public key is not valid UTF-8.".to_owned())?;
    PublicKey::decode(text).map_err(|err| format!("Invalid updater public key: {err}"))
}

fn decode_signature_bytes(sig_bytes: &[u8]) -> Result<Signature, String> {
    let raw_str = std::str::from_utf8(sig_bytes)
        .map_err(|_| "Manifest signature is not valid UTF-8.".to_owned())?
        .trim();
    if raw_str.is_empty() {
        return Err("Manifest signature is empty.".to_owned());
    }
    decode_signature_b64(raw_str)
}

fn decode_signature_b64(sig_b64: &str) -> Result<Signature, String> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(sig_b64.trim())
        .map_err(|err| format!("Invalid base64 signature encoding: {err}"))?;
    let text = std::str::from_utf8(&decoded)
        .map_err(|_| "Decoded signature is not valid UTF-8.".to_owned())?;
    Signature::decode(text).map_err(|err| format!("Invalid minisign signature: {err}"))
}

fn parse_strict_semver(raw: &str) -> Result<Version, String> {
    if raw.is_empty() || raw != raw.trim() {
        return Err(format!("Invalid version string '{raw}'."));
    }
    let trimmed = raw.strip_prefix('v').unwrap_or(raw);
    Version::parse(trimmed).map_err(|err| format!("Invalid SemVer version '{raw}': {err}"))
}

fn extract_signed_version(trusted_comment: &str) -> Result<Version, String> {
    let mut found: Option<&str> = None;
    for field in trusted_comment.split('\t') {
        if let Some(ver) = field.strip_prefix("version:") {
            if found.is_some() {
                return Err(
                    "Signature trusted comment contains duplicate version fields.".to_owned(),
                );
            }
            found = Some(ver);
        }
    }
    let version_str = found.ok_or_else(|| {
        "Signature is missing required signed app version in trusted comment.".to_owned()
    })?;
    parse_strict_semver(version_str)
}

/// Cryptographically authenticates raw manifest bytes against the detached `.sig` and
/// embedded public key BEFORE any JSON parsing occurs.
fn authenticate_manifest_bytes(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
) -> Result<Version, String> {
    if manifest_bytes.is_empty() {
        return Err("Update manifest is empty.".to_owned());
    }
    let public_key = decode_public_key(pubkey_b64)?;
    let signature = decode_signature_bytes(sig_bytes)?;

    public_key
        .verify(manifest_bytes, &signature, true)
        .map_err(|err| match err {
            minisign_verify::Error::UnexpectedKeyId => "Update blocked. The signing key differs from this installation. Check the official Nimble GitHub releases for migration instructions.".to_owned(),
            _ => format!("Manifest signature verification failed: {err}"),
        })?;

    // Only read trusted_comment after `verify` authenticated the global signature.
    extract_signed_version(signature.trusted_comment())
}

fn validate_package_signature_envelope(
    sig_b64: &str,
    expected_version: &Version,
) -> Result<(), String> {
    let signature = decode_signature_b64(sig_b64)?;
    let signed_version = extract_signed_version(signature.trusted_comment())?;
    if signed_version != *expected_version {
        return Err(format!(
            "Package signature version '{signed_version}' does not match manifest version '{expected_version}'."
        ));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse_and_validate_manifest(
    manifest_bytes: &[u8],
    signed_version: &Version,
) -> Result<ValidatedManifest, String> {
    let raw_json: serde_json::Value = serde_json::from_slice(manifest_bytes)
        .map_err(|err| format!("Authenticated manifest is not valid JSON: {err}"))?;
    if !raw_json.is_object() {
        return Err("Authenticated manifest root must be a JSON object.".to_owned());
    }

    let raw: RawSignedManifest = serde_json::from_value(raw_json.clone()).map_err(|err| {
        format!("Manifest is missing required fields or has invalid types: {err}")
    })?;

    let version = parse_strict_semver(&raw.version)?;
    if version != *signed_version {
        return Err(format!(
            "Manifest version '{version}' does not match signed version '{signed_version}'."
        ));
    }
    if raw.pub_date.trim().is_empty() {
        return Err("Manifest pub_date must be non-empty.".to_owned());
    }
    if raw.sequence == 0 {
        return Err("Manifest sequence must be a positive integer (>= 1).".to_owned());
    }
    if raw.expires == 0 {
        return Err("Manifest expires must be a positive Unix epoch timestamp.".to_owned());
    }
    if raw.rollout > 100 {
        return Err("Manifest rollout must be an integer between 0 and 100.".to_owned());
    }
    if raw.platforms.is_empty() {
        return Err("Manifest platforms map must not be empty.".to_owned());
    }
    // Keep notes bound to schema (empty string allowed).
    let _ = &raw.notes;

    // Validate full compatibility with tauri-plugin-updater's static format & RFC3339 pub_date.
    let remote_release: RemoteRelease = serde_json::from_value(raw_json.clone())
        .map_err(|err| format!("Manifest failed Tauri static manifest validation: {err}"))?;
    if !matches!(remote_release.data, RemoteReleaseInner::Static { .. }) {
        return Err("Manifest must use Tauri static platforms format.".to_owned());
    }

    for (target_key, platform) in &raw.platforms {
        if target_key.is_empty()
            || !target_key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "Manifest contains invalid platform target '{target_key}'."
            ));
        }
        let asset_url = Url::parse(platform.url.trim())
            .map_err(|err| format!("Invalid platform URL for '{target_key}': {err}"))?;
        validate_github_release_asset_url(&asset_url, &version)?;
        validate_package_signature_envelope(&platform.signature, &version)?;
    }

    let disabled_extensions =
        crate::extensions::sanitize_disabled_extension_ids(&raw.disabled_extensions)?;

    Ok(ValidatedManifest {
        version,
        sequence: raw.sequence,
        expires: raw.expires,
        rollout: raw.rollout,
        paused: raw.paused,
        disabled_extensions,
        manifest_sha256: sha256_hex(manifest_bytes),
        raw_json,
    })
}

fn generate_rollout_bucket() -> Result<u8, String> {
    // Rejection sampling over [0, 200) yields a uniform bucket in 0..100 with zero modulo bias.
    let mut byte = [0u8; 1];
    loop {
        getrandom::fill(&mut byte)
            .map_err(|err| format!("Failed to generate local rollout bucket: {err}"))?;
        if byte[0] < 200 {
            return Ok(byte[0] % 100);
        }
    }
}

fn load_or_init_state(path: &Path) -> Result<PersistedUpdaterState, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let state: PersistedUpdaterState = serde_json::from_slice(&bytes)
                .map_err(|err| format!("Corrupted local updater state: {err}"))?;
            validate_persisted_state(&state)?;
            Ok(state)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let state = PersistedUpdaterState {
                schema_version: STATE_SCHEMA_VERSION,
                rollout_bucket: generate_rollout_bucket()?,
                last_accepted_sequence: None,
                last_accepted_manifest_sha256: None,
                last_accepted_version: None,
                disabled_extensions: Vec::new(),
            };
            save_state(path, &state)?;
            Ok(state)
        }
        Err(err) => Err(format!("Failed to read local updater state: {err}")),
    }
}

fn validate_persisted_state(state: &PersistedUpdaterState) -> Result<(), String> {
    if state.schema_version != STATE_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported local updater state schema version {}.",
            state.schema_version
        ));
    }
    if state.rollout_bucket >= 100 {
        return Err("Corrupted local updater rollout bucket.".to_owned());
    }
    crate::extensions::sanitize_disabled_extension_ids(&state.disabled_extensions)
        .map_err(|_| "Corrupted local updater disabled_extensions list.".to_owned())?;
    match (
        state.last_accepted_sequence,
        state.last_accepted_manifest_sha256.as_deref(),
    ) {
        (None, None) => Ok(()),
        (Some(seq), Some(digest)) if seq >= 1 && is_valid_sha256_hex(digest) => Ok(()),
        _ => Err("Corrupted local updater sequence/digest state.".to_owned()),
    }
}

fn save_state(path: &Path, state: &PersistedUpdaterState) -> Result<(), String> {
    let encoded = serde_json::to_vec_pretty(state)
        .map_err(|err| format!("Failed to serialize updater state: {err}"))?;
    crate::platform::paths::write_file_atomic(path, &encoded)
        .map_err(|err| format!("Failed to persist updater state: {err}"))?;
    crate::platform::paths::set_private_file_permissions(path);
    Ok(())
}

fn evaluate_signed_manifest(
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
    pubkey_b64: &str,
    current_version: &Version,
    now_unix_secs: u64,
    state_path: &Path,
    updater: &Updater,
) -> Result<UpdateDecision, String> {
    // 1. Authenticate raw bytes before parsing anything.
    let signed_version = authenticate_manifest_bytes(manifest_bytes, sig_bytes, pubkey_b64)?;

    // 2. Parse & validate strict static manifest schema, GitHub repo/tag URLs, and sig envelopes.
    let manifest = parse_and_validate_manifest(manifest_bytes, &signed_version)?;

    // 3. Reject expired manifests.
    if now_unix_secs >= manifest.expires {
        return Err(format!(
            "Update manifest expired at Unix timestamp {} (now: {now_unix_secs}).",
            manifest.expires
        ));
    }

    // 4. Reject downgrade to any older version before mutating persisted state.
    if manifest.version < *current_version {
        return Err(format!(
            "Rejected older update manifest version {} (running {current_version}).",
            manifest.version
        ));
    }

    // 5. Load persisted state and enforce monotonic sequence + digest pinning (allow identical recheck).
    let mut persisted = load_or_init_state(state_path)?;
    let should_advance_state = match (
        persisted.last_accepted_sequence,
        persisted.last_accepted_manifest_sha256.as_deref(),
    ) {
        (Some(prev_seq), Some(prev_digest)) => {
            if manifest.sequence < prev_seq {
                return Err(format!(
                    "Rejected stale manifest sequence {} (already accepted {prev_seq}).",
                    manifest.sequence
                ));
            }
            if manifest.sequence == prev_seq {
                if prev_digest != manifest.manifest_sha256 {
                    return Err(format!(
                        "Rejected altered manifest reusing sequence {}.",
                        manifest.sequence
                    ));
                }
                false
            } else {
                true
            }
        }
        (None, None) => true,
        _ => return Err("Corrupted local updater sequence state.".to_owned()),
    };

    let persist_if_advanced = |persisted: &mut PersistedUpdaterState| -> Result<(), String> {
        if should_advance_state {
            persisted.last_accepted_sequence = Some(manifest.sequence);
            persisted.last_accepted_manifest_sha256 = Some(manifest.manifest_sha256.clone());
            persisted.last_accepted_version = Some(manifest.version.to_string());
            persisted.disabled_extensions = manifest.disabled_extensions.clone();
            save_state(state_path, persisted)?;
        }
        Ok(())
    };

    // 6. Respect kill switch (latch newer sequence so old unpaused manifests cannot replay).
    if manifest.paused {
        persist_if_advanced(&mut persisted)?;
        return Ok(UpdateDecision::Paused);
    }

    // 7. Reject same version as an update candidate (latch newer sequence for current version).
    if manifest.version == *current_version {
        persist_if_advanced(&mut persisted)?;
        return Ok(UpdateDecision::SameVersion);
    }

    // 8. Enforce local rollout eligibility (bucket in 0..100 must be strictly less than rollout 0..=100).
    if persisted.rollout_bucket >= manifest.rollout {
        persist_if_advanced(&mut persisted)?;
        return Ok(UpdateDecision::RolloutDeferred);
    }

    // 9. Restore via locked tauri-plugin-updater 2.14.1 (`requireSignedVersion = true` enforced).
    let Some(update) = updater
        .restore_update(manifest.raw_json.clone())
        .map_err(|err| format!("Failed to restore verified update for this target: {err}"))?
    else {
        return Ok(UpdateDecision::SameVersion);
    };

    // 10. Re-validate restored target URL, version, and signature envelope.
    let restored_version = parse_strict_semver(&update.version)?;
    if restored_version != manifest.version {
        return Err(format!(
            "Restored update version '{restored_version}' does not match manifest version '{}'.",
            manifest.version
        ));
    }
    validate_github_release_asset_url(&update.download_url, &manifest.version)?;
    validate_package_signature_envelope(&update.signature, &manifest.version)?;

    persist_if_advanced(&mut persisted)?;

    let approved = ApprovedOffer {
        version: manifest.version,
        sequence: manifest.sequence,
        manifest_sha256: manifest.manifest_sha256,
        target: update.target.clone(),
        download_url: update.download_url.clone(),
        package_signature: update.signature.clone(),
    };

    Ok(UpdateDecision::Available(Box::new(RestoredOffer {
        update,
        approved,
    })))
}

fn verify_approval_unchanged(
    approved: &ApprovedOffer,
    refreshed: &ApprovedOffer,
) -> Result<(), String> {
    if refreshed.version != approved.version {
        return Err(format!(
            "Available update version changed from {} to {} after approval; please check for updates again.",
            approved.version, refreshed.version
        ));
    }
    if refreshed.target != approved.target
        || refreshed.download_url != approved.download_url
        || refreshed.package_signature != approved.package_signature
    {
        return Err(
            "Update package metadata changed after approval; please check for updates again."
                .to_owned(),
        );
    }
    if refreshed.sequence < approved.sequence {
        return Err("Refreshed update sequence regressed below approved sequence.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;
