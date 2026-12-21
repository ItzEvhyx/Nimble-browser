use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use ring::signature::{Ed25519KeyPair, KeyPair};
use semver::Version;
use serde_json::{Value, json};
use tauri::App;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use url::Url;

use super::*;

const TEST_ENDPOINT: &str =
    "https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json";
const TEST_TARGET: &str = "linux-x86_64";
const TEST_NOW: u64 = 1_800_000_000;
const TEST_EXPIRES: u64 = TEST_NOW + 86_400;

static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nimble-updater-test-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create isolated temp dir");
        Self { path }
    }

    fn state_path(&self) -> PathBuf {
        self.path.join(STATE_FILE_NAME)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Ephemeral Ed25519 minisign test signer backed by `ring` (standard crypto library).
struct EphemeralMinisignKey {
    key_id: [u8; 8],
    keypair: Ed25519KeyPair,
}

impl EphemeralMinisignKey {
    fn generate() -> Self {
        let mut seed = [0u8; 32];
        let mut key_id = [0u8; 8];
        getrandom::fill(&mut seed).expect("generate ephemeral ed25519 seed");
        getrandom::fill(&mut key_id).expect("generate ephemeral key id");
        let keypair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("create ed25519 keypair");
        Self { key_id, keypair }
    }

    fn pubkey_b64(&self) -> String {
        let mut raw_pub = Vec::with_capacity(42);
        raw_pub.extend_from_slice(b"Ed");
        raw_pub.extend_from_slice(&self.key_id);
        raw_pub.extend_from_slice(self.keypair.public_key().as_ref());
        let key_line = base64::engine::general_purpose::STANDARD.encode(raw_pub);

        let mut id_hex = String::with_capacity(16);
        for b in self.key_id.iter().rev() {
            use std::fmt::Write;
            let _ = write!(&mut id_hex, "{b:02X}");
        }
        let minisign_pub =
            format!("untrusted comment: minisign public key: {id_hex}\n{key_line}\n");
        base64::engine::general_purpose::STANDARD.encode(minisign_pub)
    }

    fn sign_b64(&self, data: &[u8], filename: &str, app_version: Option<&str>) -> String {
        let sig = self.keypair.sign(data);
        let mut raw_sig = Vec::with_capacity(74);
        raw_sig.extend_from_slice(b"Ed");
        raw_sig.extend_from_slice(&self.key_id);
        raw_sig.extend_from_slice(sig.as_ref());
        let sig_line = base64::engine::general_purpose::STANDARD.encode(raw_sig);

        let trusted_comment = match app_version {
            Some(ver) => format!("timestamp:{TEST_NOW}\tfile:{filename}\tversion:{ver}"),
            None => format!("timestamp:{TEST_NOW}\tfile:{filename}"),
        };

        let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
        global_msg.extend_from_slice(sig.as_ref());
        global_msg.extend_from_slice(trusted_comment.as_bytes());
        let global_sig = self.keypair.sign(&global_msg);
        let global_line = base64::engine::general_purpose::STANDARD.encode(global_sig.as_ref());

        let minisign_sig = format!(
            "untrusted comment: signature from ephemeral test key\n\
             {sig_line}\n\
             trusted comment: {trusted_comment}\n\
             {global_line}\n"
        );
        base64::engine::general_purpose::STANDARD.encode(minisign_sig)
    }
}

fn build_mock_app(pubkey_b64: &str, current_version: &str, target: &str) -> App<MockRuntime> {
    let mut ctx = mock_context(noop_assets());
    ctx.config_mut().plugins.0.insert(
        "updater".to_owned(),
        json!({
            "pubkey": pubkey_b64,
            "endpoints": [TEST_ENDPOINT],
            "requireSignedVersion": true
        }),
    );
    ctx.package_info_mut().version = Version::parse(current_version).expect("valid version");

    mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().target(target).build())
        .build(ctx)
        .expect("build mock tauri app")
}

fn build_test_updater(app: &App<MockRuntime>) -> Updater {
    let config = validate_plugin_config_from_app(app.handle()).expect("valid test config");
    build_hardened_updater(app.handle(), &config).expect("build hardened updater")
}

fn synthetic_manifest_json(
    key: &EphemeralMinisignKey,
    version: &str,
    sequence: u64,
    expires: u64,
    rollout: u8,
    paused: bool,
    payload: &[u8],
) -> (Vec<u8>, Vec<u8>) {
    let pkg_sig = key.sign_b64(payload, "nimble-linux-x64", Some(version));
    let manifest_val = json!({
        "version": version,
        "pub_date": "2026-12-20T00:00:00Z",
        "notes": format!("Nimble v{version}"),
        "sequence": sequence,
        "expires": expires,
        "rollout": rollout,
        "paused": paused,
        "platforms": {
            TEST_TARGET: {
                "url": format!(
                    "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v{version}/nimble-linux-x64"
                ),
                "signature": pkg_sig
            }
        }
    });
    let bytes = serde_json::to_vec(&manifest_val).expect("serialize manifest");
    let sig = key
        .sign_b64(&bytes, MANIFEST_FILENAME, Some(version))
        .into_bytes();
    (bytes, sig)
}

fn write_state_with_bucket(path: &Path, bucket: u8, seq: Option<u64>, digest: Option<&str>) {
    let state = PersistedUpdaterState {
        schema_version: STATE_SCHEMA_VERSION,
        rollout_bucket: bucket,
        last_accepted_sequence: seq,
        last_accepted_manifest_sha256: digest.map(str::to_owned),
        last_accepted_version: seq.map(|_| "1.1.0".to_owned()),
        disabled_extensions: Vec::new(),
    };
    save_state(path, &state).expect("write test state");
}

#[test]
fn shipping_tauri_conf_passes_strict_updater_config_validation() {
    let conf_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json");
    let raw: Value = serde_json::from_slice(&fs::read(conf_path).expect("read tauri.conf.json"))
        .expect("parse tauri.conf.json");
    let updater_cfg = raw
        .get("plugins")
        .and_then(|p| p.get("updater"))
        .expect("plugins.updater must exist");
    let validated = validate_plugin_config_value(updater_cfg)
        .expect("shipping tauri.conf.json updater config must pass validation");
    assert_eq!(validated.manifest_url.as_str(), TEST_ENDPOINT);
    assert_eq!(
        validated.signature_url.as_str(),
        "https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json.sig"
    );
}

#[test]
fn plugin_config_rejects_missing_require_signed_version_and_unsafe_flags() {
    let key = EphemeralMinisignKey::generate();

    let missing_rsv = json!({
        "pubkey": key.pubkey_b64(),
        "endpoints": [TEST_ENDPOINT]
    });
    assert!(validate_plugin_config_value(&missing_rsv).is_err());

    for flag in [
        "allowDowngrades",
        "dangerousInsecureTransportProtocol",
        "dangerousAcceptInvalidCerts",
        "dangerousAcceptInvalidHostnames",
    ] {
        let bad = json!({
            "pubkey": key.pubkey_b64(),
            "endpoints": [TEST_ENDPOINT],
            "requireSignedVersion": true,
            flag: true
        });
        assert!(
            validate_plugin_config_value(&bad).is_err(),
            "flag {flag} must be rejected"
        );
    }
}

#[test]
fn real_tauri_cli_prehashed_ed_vector_authenticates_and_verifies_payload() {
    // Disposable ephemeral keypair generated with `tauri signer generate` and signed with
    // `tauri signer sign --app-version 1.2.0` (prehashed ED algorithm). Secret key discarded.
    const DISPOSABLE_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDJEQThCNDU5RkY1ODlDQjkKUldTNW5Gai9XYlNvTFdTQWVyNGVheWd4V3dUenNOZ1E4KzExZlFDSVRIZWF0WU5KWEhvemJTbjUK";
    const MANIFEST_JSON: &str = r#"{"version":"1.2.0","pub_date":"2026-12-20T00:00:00Z","notes":"Synthetic ED test","sequence":7,"expires":4102444800,"rollout":100,"paused":false,"platforms":{"linux-x86_64":{"url":"https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.2.0/nimble-linux-x64","signature":"dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTNW5Gai9XYlNvTFNHYXBDQzZ4K1FZQ1VNcHZtUmdwUE9XeCtreG0wc2gyRWlRazZsZFh6MnFhUWFGWFdlZWlhc2tmL1hhSGJUZ1RWQlpIZi9GNzhlaE0vd3dYVFhnUXdBPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NzM3NjcwCWZpbGU6bmltYmxlLWxpbnV4LXg2NAl2ZXJzaW9uOjEuMi4wCjRoTjVhTnFyMVNObmxyL1VET0pSeDgrOXovWFFPdUhOUUZIZmZoaVNtVHVJT3ptdjd5RnE4VGgwNFVXOGd5bXJGWjNaNUM1dVBvY05TSjBFN0tQZkRBPT0K"}}}"#;
    const MANIFEST_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTNW5Gai9XYlNvTGZmVHViU2VwTUhTbjhXOFk5MXpENHNwbG9NTmxUcGpIZzdUN1d3RWZ3NXBVNmdwa0VkK0ZTTytBTVBYdHc0Q1dnSHVoRkZRZGhpQWNYcTdHaTdSQWdRPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NzM3NjcxCWZpbGU6bGF0ZXN0Lmpzb24JdmVyc2lvbjoxLjIuMApjNEZ2VVF0SVNxQjF6SUNxVzJOekx2VXczaHBFOTAzbW1jV3N5YVcxTXdMRVJVK2lFb1VlK0VaY0h4bWxEc1lGZFdJVm5VMHdTSG5HVnR4UlF0QmhDUT09Cg==";
    const SYNTHETIC_PAYLOAD: &[u8] = b"synthetic-payload-v1.2.0";

    let tmp = TempDirGuard::new("ed-vector");
    let app = build_mock_app(DISPOSABLE_PUBKEY, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    let decision = evaluate_signed_manifest(
        MANIFEST_JSON.as_bytes(),
        MANIFEST_SIG.as_bytes(),
        DISPOSABLE_PUBKEY,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("valid ED-signed manifest must succeed");

    let UpdateDecision::Available(offer) = decision else {
        panic!("expected Available update decision");
    };
    assert_eq!(offer.update.version, "1.2.0");
    offer
        .update
        .verify(SYNTHETIC_PAYLOAD)
        .expect("matching signed payload must verify");
    assert!(
        offer.update.verify(b"tampered-payload").is_err(),
        "tampered payload must fail verification"
    );
}

#[test]
fn positive_end_to_end_check_identical_recheck_and_payload_verification() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"synthetic-nimble-v1.1.0-binary";
    let (manifest_bytes, sig_bytes) =
        synthetic_manifest_json(&key, "1.1.0", 42, TEST_EXPIRES, 100, false, payload);

    let tmp = TempDirGuard::new("positive-e2e");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    let first = evaluate_signed_manifest(
        &manifest_bytes,
        &sig_bytes,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("initial check must accept valid newer manifest");

    let UpdateDecision::Available(first_offer) = first else {
        panic!("expected Available");
    };
    assert_eq!(first_offer.update.version, "1.1.0");
    assert_eq!(first_offer.approved.sequence, 42);
    first_offer
        .update
        .verify(payload)
        .expect("signed payload must verify");
    assert!(first_offer.update.verify(b"corrupted").is_err());

    // Persisted state must have sequence, digest, and a rollout bucket in 0..100.
    let saved = load_or_init_state(&tmp.state_path()).expect("load persisted state");
    assert!(saved.rollout_bucket < 100);
    assert_eq!(saved.last_accepted_sequence, Some(42));
    assert_eq!(
        saved.last_accepted_manifest_sha256.as_deref(),
        Some(sha256_hex(&manifest_bytes).as_str())
    );

    // Identical recheck at install time must be permitted and match approval.
    let recheck = evaluate_signed_manifest(
        &manifest_bytes,
        &sig_bytes,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW + 60,
        &tmp.state_path(),
        &updater,
    )
    .expect("identical recheck must be allowed");
    let UpdateDecision::Available(second_offer) = recheck else {
        panic!("expected Available on identical recheck");
    };
    verify_approval_unchanged(&first_offer.approved, &second_offer.approved)
        .expect("identical recheck must pass approval check");
}

#[test]
fn rejects_missing_tampered_wrong_key_and_unversioned_manifest_signatures() {
    let key = EphemeralMinisignKey::generate();
    let other_key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"synthetic-payload";
    let (manifest_bytes, sig_bytes) =
        synthetic_manifest_json(&key, "1.1.0", 10, TEST_EXPIRES, 100, false, payload);

    // Missing / empty signature
    assert!(authenticate_manifest_bytes(&manifest_bytes, b"", &pubkey).is_err());
    // Garbage signature
    assert!(authenticate_manifest_bytes(&manifest_bytes, b"not-base64!!!", &pubkey).is_err());
    // Wrong key
    let wrong_key_sig = other_key
        .sign_b64(&manifest_bytes, MANIFEST_FILENAME, Some("1.1.0"))
        .into_bytes();
    assert!(
        authenticate_manifest_bytes(&manifest_bytes, &wrong_key_sig, &pubkey)
            .unwrap_err()
            .contains("signing key differs")
    );
    // Tampered manifest bytes (even whitespace)
    let mut tampered = manifest_bytes.clone();
    tampered.push(b' ');
    assert!(authenticate_manifest_bytes(&tampered, &sig_bytes, &pubkey).is_err());
    // Unversioned signature (missing --app-version)
    let unversioned_sig = key
        .sign_b64(&manifest_bytes, MANIFEST_FILENAME, None)
        .into_bytes();
    assert!(authenticate_manifest_bytes(&manifest_bytes, &unversioned_sig, &pubkey).is_err());
    // Signed version mismatch (sig says 1.2.0, manifest says 1.1.0)
    let mismatched_sig = key
        .sign_b64(&manifest_bytes, MANIFEST_FILENAME, Some("1.2.0"))
        .into_bytes();
    let signed_ver = authenticate_manifest_bytes(&manifest_bytes, &mismatched_sig, &pubkey)
        .expect("signature itself verifies against key");
    assert!(parse_and_validate_manifest(&manifest_bytes, &signed_ver).is_err());
}

#[test]
fn rejects_expired_older_same_version_stale_and_altered_same_sequence() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"payload";
    let tmp = TempDirGuard::new("policy-rejects");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    // Expired manifest (expires == now and expires < now)
    for exp in [TEST_NOW, TEST_NOW - 1] {
        let (bytes, sig) = synthetic_manifest_json(&key, "1.1.0", 5, exp, 100, false, payload);
        let err = evaluate_signed_manifest(
            &bytes,
            &sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .err()
        .expect("expired manifest must be rejected");
        assert!(err.contains("expired"), "unexpected error: {err}");
    }

    // Older version (downgrade)
    let (older_bytes, older_sig) =
        synthetic_manifest_json(&key, "1.0.8", 5, TEST_EXPIRES, 100, false, payload);
    let err = evaluate_signed_manifest(
        &older_bytes,
        &older_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .err()
    .expect("older version must be rejected");
    assert!(err.contains("older"), "unexpected error: {err}");

    // Same version (1.0.9 -> never offered)
    let (same_bytes, same_sig) =
        synthetic_manifest_json(&key, "1.0.9", 5, TEST_EXPIRES, 100, false, payload);
    let decision = evaluate_signed_manifest(
        &same_bytes,
        &same_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("valid same-version manifest evaluates cleanly to SameVersion");
    assert!(matches!(decision, UpdateDecision::SameVersion));

    // Accept sequence 10 for 1.1.0
    let (seq10_bytes, seq10_sig) =
        synthetic_manifest_json(&key, "1.1.0", 10, TEST_EXPIRES, 100, false, payload);
    let decision = evaluate_signed_manifest(
        &seq10_bytes,
        &seq10_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("sequence 10 must be accepted");
    assert!(matches!(decision, UpdateDecision::Available(_)));

    // Stale sequence 9 (even for higher version 1.2.0!) must be rejected
    let (stale_bytes, stale_sig) =
        synthetic_manifest_json(&key, "1.2.0", 9, TEST_EXPIRES, 100, false, payload);
    let err = evaluate_signed_manifest(
        &stale_bytes,
        &stale_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .err()
    .expect("stale sequence must be rejected");
    assert!(err.contains("stale"), "unexpected error: {err}");

    // Altered manifest reusing sequence 10 (different notes -> different digest) must be rejected
    let (altered_bytes, altered_sig) =
        synthetic_manifest_json(&key, "1.1.0", 10, TEST_EXPIRES + 10, 100, false, payload);
    let err = evaluate_signed_manifest(
        &altered_bytes,
        &altered_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .err()
    .expect("altered same sequence must be rejected");
    assert!(err.contains("altered"), "unexpected error: {err}");
}

#[test]
fn respects_pause_and_latches_sequence_against_replay() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"payload";
    let tmp = TempDirGuard::new("pause-latch");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    let (unpaused_bytes, unpaused_sig) =
        synthetic_manifest_json(&key, "1.1.0", 20, TEST_EXPIRES, 100, false, payload);
    let (paused_bytes, paused_sig) =
        synthetic_manifest_json(&key, "1.1.0", 21, TEST_EXPIRES, 100, true, payload);

    // First see unpaused seq 20 -> Available
    assert!(matches!(
        evaluate_signed_manifest(
            &unpaused_bytes,
            &unpaused_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("seq 20"),
        UpdateDecision::Available(_)
    ));

    // Publisher activates kill switch at seq 21 -> Paused, and seq 21 is latched
    assert!(matches!(
        evaluate_signed_manifest(
            &paused_bytes,
            &paused_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("seq 21 paused"),
        UpdateDecision::Paused
    ));

    // Replaying earlier unpaused seq 20 must now be rejected!
    assert!(
        evaluate_signed_manifest(
            &unpaused_bytes,
            &unpaused_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .is_err(),
        "replaying unpaused manifest after kill switch must fail"
    );
}

#[test]
fn enforces_rollout_bucket_boundaries_and_install_time_rollout_drop() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"payload";
    let tmp = TempDirGuard::new("rollout");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    // Bucket 50: rollout 0 -> deferred; rollout 50 -> deferred; rollout 51 -> available
    write_state_with_bucket(&tmp.state_path(), 50, None, None);

    let (r0_bytes, r0_sig) =
        synthetic_manifest_json(&key, "1.1.0", 1, TEST_EXPIRES, 0, false, payload);
    assert!(matches!(
        evaluate_signed_manifest(
            &r0_bytes,
            &r0_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("rollout 0"),
        UpdateDecision::RolloutDeferred
    ));

    let (r50_bytes, r50_sig) =
        synthetic_manifest_json(&key, "1.1.0", 2, TEST_EXPIRES, 50, false, payload);
    assert!(matches!(
        evaluate_signed_manifest(
            &r50_bytes,
            &r50_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("rollout 50"),
        UpdateDecision::RolloutDeferred
    ));

    let (r51_bytes, r51_sig) =
        synthetic_manifest_json(&key, "1.1.0", 3, TEST_EXPIRES, 51, false, payload);
    assert!(matches!(
        evaluate_signed_manifest(
            &r51_bytes,
            &r51_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("rollout 51"),
        UpdateDecision::Available(_)
    ));

    // Rollout dialed back to 25 at seq 4 -> deferred (install would reject!)
    let (r25_bytes, r25_sig) =
        synthetic_manifest_json(&key, "1.1.0", 4, TEST_EXPIRES, 25, false, payload);
    assert!(matches!(
        evaluate_signed_manifest(
            &r25_bytes,
            &r25_sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .expect("rollout 25"),
        UpdateDecision::RolloutDeferred
    ));
}

#[test]
fn rejects_changed_approval_at_install_time() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload_a = b"payload-a";
    let payload_b = b"payload-b";
    let tmp = TempDirGuard::new("approval-change");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    let (m1_bytes, m1_sig) =
        synthetic_manifest_json(&key, "1.1.0", 10, TEST_EXPIRES, 100, false, payload_a);
    let UpdateDecision::Available(approved_offer) = evaluate_signed_manifest(
        &m1_bytes,
        &m1_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("approve 1.1.0") else {
        panic!("expected Available");
    };

    // Case 1: Benign metadata extension (seq 11, same version + same asset + same pkg sig) -> OK
    let (m_ext_bytes, m_ext_sig) = synthetic_manifest_json(
        &key,
        "1.1.0",
        11,
        TEST_EXPIRES + 3600,
        100,
        false,
        payload_a,
    );
    let UpdateDecision::Available(ext_offer) = evaluate_signed_manifest(
        &m_ext_bytes,
        &m_ext_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("refresh extended expiry") else {
        panic!("expected Available");
    };
    verify_approval_unchanged(&approved_offer.approved, &ext_offer.approved)
        .expect("identical artifact with bumped expiry sequence must pass");

    // Case 2: Version changed from 1.1.0 to 1.2.0 -> MUST REJECT
    let (m2_bytes, m2_sig) =
        synthetic_manifest_json(&key, "1.2.0", 12, TEST_EXPIRES, 100, false, payload_a);
    let UpdateDecision::Available(new_ver_offer) = evaluate_signed_manifest(
        &m2_bytes,
        &m2_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("refresh 1.2.0") else {
        panic!("expected Available");
    };
    assert!(
        verify_approval_unchanged(&approved_offer.approved, &new_ver_offer.approved).is_err(),
        "version change after approval must be rejected"
    );

    // Case 3: Same version 1.1.0 but swapped binary signature -> MUST REJECT
    let (m_swap_bytes, m_swap_sig) =
        synthetic_manifest_json(&key, "1.1.0", 13, TEST_EXPIRES, 100, false, payload_b);
    let UpdateDecision::Available(swap_offer) = evaluate_signed_manifest(
        &m_swap_bytes,
        &m_swap_sig,
        &pubkey,
        &Version::new(1, 0, 9),
        TEST_NOW,
        &tmp.state_path(),
        &updater,
    )
    .expect("refresh swapped payload") else {
        panic!("expected Available");
    };
    assert!(
        verify_approval_unchanged(&approved_offer.approved, &swap_offer.approved).is_err(),
        "changed package signature after approval must be rejected"
    );
}

#[test]
fn rejects_absent_target_and_invalid_schema_fields() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"payload";
    let tmp = TempDirGuard::new("absent-target");

    // Mock app expecting darwin-aarch64 while manifest only contains linux-x86_64
    let app = build_mock_app(&pubkey, "1.0.9", "darwin-aarch64");
    let updater = build_test_updater(&app);
    let (bytes, sig) =
        synthetic_manifest_json(&key, "1.1.0", 10, TEST_EXPIRES, 100, false, payload);
    assert!(
        evaluate_signed_manifest(
            &bytes,
            &sig,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .is_err(),
        "absent target must be rejected"
    );

    // Missing/invalid required fields (sequence=0, rollout=101, missing paused, dynamic manifest)
    let pkg_sig = key.sign_b64(payload, "nimble-linux-x64", Some("1.1.0"));
    let bad_manifests = vec![
        json!({
            "version": "1.1.0",
            "pub_date": "2026-12-20T00:00:00Z",
            "notes": "n",
            "sequence": 0,
            "expires": TEST_EXPIRES,
            "rollout": 100,
            "paused": false,
            "platforms": { TEST_TARGET: { "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64", "signature": pkg_sig } }
        }),
        json!({
            "version": "1.1.0",
            "pub_date": "2026-12-20T00:00:00Z",
            "notes": "n",
            "sequence": 1,
            "expires": TEST_EXPIRES,
            "rollout": 101,
            "paused": false,
            "platforms": { TEST_TARGET: { "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64", "signature": pkg_sig } }
        }),
        json!({
            "version": "1.1.0",
            "pub_date": "2026-12-20T00:00:00Z",
            "notes": "n",
            "sequence": 1,
            "expires": TEST_EXPIRES,
            "rollout": 100,
            "platforms": { TEST_TARGET: { "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64", "signature": pkg_sig } }
        }),
        json!({
            "version": "1.1.0",
            "pub_date": "2026-12-20T00:00:00Z",
            "notes": "n",
            "sequence": 1,
            "expires": TEST_EXPIRES,
            "rollout": 100,
            "paused": false,
            "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64",
            "signature": pkg_sig
        }),
    ];

    let signed_ver = Version::new(1, 1, 0);
    for (idx, val) in bad_manifests.into_iter().enumerate() {
        let raw = serde_json::to_vec(&val).unwrap();
        assert!(
            parse_and_validate_manifest(&raw, &signed_ver).is_err(),
            "bad manifest #{idx} must fail validation"
        );
    }
}

#[test]
fn validates_github_urls_and_redirect_policy() {
    let ver = Version::new(1, 1, 0);

    // Valid manifest URL
    let sig_url = validate_github_manifest_url(&Url::parse(TEST_ENDPOINT).unwrap())
        .expect("valid manifest endpoint");
    assert_eq!(
        sig_url.as_str(),
        "https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json.sig"
    );

    // Invalid manifest URLs
    for bad in [
        "http://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json",
        "https://evil.example/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json",
        "https://github.com/Other/Nimble-browser/releases/latest/download/latest.json",
        "https://github.com/ItzEvhyx/Other/releases/latest/download/latest.json",
        "https://github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json?id=123",
        "https://user:pass@github.com/ItzEvhyx/Nimble-browser/releases/latest/download/latest.json",
    ] {
        assert!(
            validate_github_manifest_url(&Url::parse(bad).unwrap()).is_err(),
            "manifest URL {bad} must be rejected"
        );
    }

    // Valid asset URL
    assert!(validate_github_release_asset_url(
        &Url::parse(
            "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64"
        )
        .unwrap(),
        &ver
    )
    .is_ok());

    // Invalid asset URLs (HTTP, wrong repo, wrong tag, missing v prefix, traversal, query)
    for bad in [
        "http://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64",
        "https://github.com/Evil/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64",
        "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/nimble-linux-x64",
        "https://github.com/ItzEvhyx/Nimble-browser/releases/download/1.1.0/nimble-linux-x64",
        "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/..%2fsecret",
        "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64?x=1",
    ] {
        assert!(
            validate_github_release_asset_url(&Url::parse(bad).unwrap(), &ver).is_err(),
            "asset URL {bad} must be rejected"
        );
    }

    // Redirect policy checks
    for host in [
        "cdn.example.org",
        "release-assets.githubusercontent.com.example.org",
    ] {
        assert!(
            validate_redirect_url(&Url::parse(&format!("https://{host}/asset")).unwrap()).is_err()
        );
    }
    assert!(
        validate_redirect_url(&Url::parse("https://objects.githubusercontent.com/asset").unwrap())
            .is_ok()
    );
    assert!(
        validate_redirect_url(
            &Url::parse(
                "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/latest.json"
            )
            .unwrap()
        )
        .is_ok()
    );
    assert!(
        validate_redirect_url(
            &Url::parse(
                "https://release-assets.githubusercontent.com/github-production-release-asset/123"
            )
            .unwrap()
        )
        .is_ok()
    );
    assert!(
        validate_redirect_url(
            &Url::parse("http://release-assets.githubusercontent.com/asset").unwrap()
        )
        .is_err()
    );
    assert!(
        validate_redirect_url(
            &Url::parse(
                "https://github.com/Evil/Nimble-browser/releases/download/v1.1.0/latest.json"
            )
            .unwrap()
        )
        .is_err()
    );
    assert!(
        validate_redirect_url(
            &Url::parse("https://user:pass@release-assets.githubusercontent.com/asset").unwrap()
        )
        .is_err()
    );
    assert!(validate_redirect_url(&Url::parse("https://127.0.0.1/asset").unwrap()).is_err());
    assert!(validate_redirect_url(&Url::parse("https://localhost/asset").unwrap()).is_err());
}

#[test]
fn rejects_unversioned_and_mismatched_package_signatures_including_in_restore_update() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"synthetic-package-bytes";
    let tmp = TempDirGuard::new("pkg-sig-version");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);

    // 1. Platform signature missing `version:` in trusted comment -> rejected at manifest check
    let unversioned_pkg_sig = key.sign_b64(payload, "nimble-linux-x64", None);
    let manifest_unver = json!({
        "version": "1.1.0",
        "pub_date": "2026-12-20T00:00:00Z",
        "notes": "unversioned pkg sig",
        "sequence": 1,
        "expires": TEST_EXPIRES,
        "rollout": 100,
        "paused": false,
        "platforms": {
            TEST_TARGET: {
                "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64",
                "signature": unversioned_pkg_sig
            }
        }
    });
    let raw_unver = serde_json::to_vec(&manifest_unver).unwrap();
    let sig_unver = key
        .sign_b64(&raw_unver, MANIFEST_FILENAME, Some("1.1.0"))
        .into_bytes();
    assert!(
        evaluate_signed_manifest(
            &raw_unver,
            &sig_unver,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .is_err(),
        "unversioned package signature must be rejected"
    );

    // 2. Platform signature bound to older version 1.0.8 while manifest announces 1.1.0 -> rejected
    let older_pkg_sig = key.sign_b64(payload, "nimble-linux-x64", Some("1.0.8"));
    let manifest_mismatch = json!({
        "version": "1.1.0",
        "pub_date": "2026-12-20T00:00:00Z",
        "notes": "mismatched pkg sig",
        "sequence": 1,
        "expires": TEST_EXPIRES,
        "rollout": 100,
        "paused": false,
        "platforms": {
            TEST_TARGET: {
                "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.1.0/nimble-linux-x64",
                "signature": older_pkg_sig
            }
        }
    });
    let raw_mismatch = serde_json::to_vec(&manifest_mismatch).unwrap();
    let sig_mismatch = key
        .sign_b64(&raw_mismatch, MANIFEST_FILENAME, Some("1.1.0"))
        .into_bytes();
    assert!(
        evaluate_signed_manifest(
            &raw_mismatch,
            &sig_mismatch,
            &pubkey,
            &Version::new(1, 0, 9),
            TEST_NOW,
            &tmp.state_path(),
            &updater,
        )
        .is_err(),
        "version-mismatched package signature must be rejected"
    );

    // 3. Even directly via `restore_update`, tauri-plugin-updater enforces `requireSignedVersion`
    let restored_unver = updater
        .restore_update(manifest_unver)
        .unwrap()
        .expect("restored update");
    assert!(
        restored_unver.verify(payload).is_err(),
        "restore_update must reject unversioned payload signatures"
    );
    let restored_mismatch = updater
        .restore_update(manifest_mismatch)
        .unwrap()
        .expect("restored update");
    assert!(
        restored_mismatch.verify(payload).is_err(),
        "restore_update must reject mismatched signed payload version"
    );
}

#[test]
fn rollout_bucket_persists_stably_and_stays_in_range() {
    let tmp = TempDirGuard::new("bucket-persist");
    let first = load_or_init_state(&tmp.state_path()).expect("init state");
    assert!(first.rollout_bucket < 100);
    assert_eq!(first.last_accepted_sequence, None);

    let second = load_or_init_state(&tmp.state_path()).expect("reload state");
    assert_eq!(
        first, second,
        "rollout bucket must remain stable across reloads"
    );
}

#[test]
fn metadata_requests_send_no_identifiers_and_fail_closed_when_signature_missing() {
    ensure_rustls_provider();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local header check server");
    let addr = listener.local_addr().unwrap();

    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept request");
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            headers.push(line.trim_end().to_owned());
        }
        let _ = write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        headers
    });

    // Verify request headers emitted by our fixed client configuration contain no identifiers.
    let client = reqwest::Client::builder()
        .user_agent(UPDATER_USER_AGENT)
        .build()
        .unwrap();
    let resp = tauri::async_runtime::block_on(
        client
            .get(format!("http://{addr}/latest.json"))
            .header(ACCEPT, "application/json")
            .header(CACHE_CONTROL, "no-cache")
            .send(),
    )
    .expect("send request");
    let body = tauri::async_runtime::block_on(read_bounded_response(resp, MAX_MANIFEST_BYTES))
        .expect("read body");
    assert_eq!(body, b"{}");

    let received_headers = server.join().expect("server thread");
    let joined = received_headers.join("\n").to_ascii_lowercase();
    assert!(
        joined.contains("user-agent: nimble-updater"),
        "expected fixed user-agent, got: {joined}"
    );
    for forbidden in [
        "cookie:",
        "authorization:",
        "x-install",
        "x-client",
        "x-device",
        "rollout",
        "bucket",
    ] {
        assert!(
            !joined.contains(forbidden),
            "unexpected identifying header '{forbidden}' in: {joined}"
        );
    }

    // `fetch_signed_manifest_pair` refuses non-HTTPS and has no unsigned fallback.
    let https_client = build_metadata_http_client().expect("https client");
    let m_url = Url::parse(&format!("http://{addr}/latest.json")).unwrap();
    let s_url = Url::parse(&format!("http://{addr}/latest.json.sig")).unwrap();
    assert!(
        tauri::async_runtime::block_on(fetch_signed_manifest_pair(&https_client, &m_url, &s_url))
            .is_err()
    );
}

#[test]
fn concurrency_guard_blocks_overlapping_operations_and_releases_on_drop() {
    let state = UpdaterState::default();
    let guard = state
        .try_begin_operation()
        .expect("first operation acquires lock");
    assert!(
        state.try_begin_operation().is_err(),
        "concurrent operation must be rejected"
    );
    drop(guard);
    state
        .try_begin_operation()
        .expect("lock must be released after guard drops");
}

#[test]
fn corrupted_persisted_state_fails_closed() {
    let tmp = TempDirGuard::new("corrupt-state");
    fs::write(tmp.state_path(), b"{not valid json").expect("write corrupt state");
    assert!(load_or_init_state(&tmp.state_path()).is_err());

    // Sequence without digest must fail closed
    fs::write(
        tmp.state_path(),
        br#"{"schema_version":1,"rollout_bucket":10,"last_accepted_sequence":5,"last_accepted_manifest_sha256":null,"last_accepted_version":null}"#,
    )
    .expect("write inconsistent state");
    assert!(load_or_init_state(&tmp.state_path()).is_err());

    // Out-of-range rollout bucket must fail closed
    fs::write(
        tmp.state_path(),
        br#"{"schema_version":1,"rollout_bucket":100,"last_accepted_sequence":null,"last_accepted_manifest_sha256":null,"last_accepted_version":null}"#,
    )
    .expect("write bad bucket");
    assert!(load_or_init_state(&tmp.state_path()).is_err());
}

#[test]
fn https_only_blocks_http_metadata_and_payload_downloads_and_bounds_body_size() {
    ensure_rustls_provider();

    // 1. Metadata client refuses HTTP URLs directly.
    let https_client = build_metadata_http_client().expect("build metadata client");
    let http_url = Url::parse("http://127.0.0.1:9/latest.json").unwrap();
    let res = tauri::async_runtime::block_on(fetch_bounded_https(
        &https_client,
        &http_url,
        MAX_MANIFEST_BYTES,
        "application/json",
    ));
    assert!(res.is_err(), "HTTP metadata fetch must be rejected");

    // 2. Payload download via tauri-plugin-updater with configure_client(https_only(true))
    //    must refuse plaintext HTTP payload URLs.
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"synthetic-payload";
    let pkg_sig = key.sign_b64(payload, "nimble-linux-x64", Some("1.1.0"));
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);
    let http_manifest = json!({
        "version": "1.1.0",
        "pub_date": "2026-12-20T00:00:00Z",
        "notes": "http test",
        "platforms": {
            TEST_TARGET: {
                "url": "http://127.0.0.1:9/nimble-linux-x64",
                "signature": pkg_sig
            }
        }
    });
    let update = updater
        .restore_update(http_manifest)
        .expect("restore_update")
        .expect("newer version");
    let dl_err = tauri::async_runtime::block_on(update.download(|_, _| {}, || {}));
    assert!(
        dl_err.is_err(),
        "configure_client(https_only(true)) must reject HTTP payload download"
    );

    // 3. Bounded response reader rejects oversized Content-Length, oversized stream, and 404.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        for case in 0..4 {
            let (mut socket, _) = listener.accept().expect("accept connection");
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut request_line = String::new();
            let _ = reader.read_line(&mut request_line);
            loop {
                let mut hdr = String::new();
                if reader.read_line(&mut hdr).unwrap_or(0) == 0 || hdr == "\r\n" {
                    break;
                }
            }
            match case {
                0 => {
                    // Valid small response
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
                    );
                }
                1 => {
                    // Declared Content-Length exceeding max_bytes (16)
                    let body = "x".repeat(32);
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                2 => {
                    // Streaming body without Content-Length exceeding max_bytes (16)
                    let body = "y".repeat(64);
                    let _ = write!(socket, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}");
                }
                _ => {
                    // 404 Not Found (failed download / missing .sig)
                    let _ = write!(
                        socket,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                }
            }
        }
    });

    let test_client = reqwest::Client::new();
    let base = format!("http://{addr}");

    let ok_bytes = tauri::async_runtime::block_on(async {
        let resp = test_client.get(format!("{base}/ok")).send().await.unwrap();
        read_bounded_response(resp, 16).await
    })
    .expect("valid bounded body must succeed");
    assert_eq!(ok_bytes, b"hello");

    let cl_err = tauri::async_runtime::block_on(async {
        let resp = test_client
            .get(format!("{base}/big-cl"))
            .send()
            .await
            .unwrap();
        read_bounded_response(resp, 16).await
    });
    assert!(cl_err.is_err(), "oversized Content-Length must fail");

    let stream_err = tauri::async_runtime::block_on(async {
        let resp = test_client
            .get(format!("{base}/big-stream"))
            .send()
            .await
            .unwrap();
        read_bounded_response(resp, 16).await
    });
    assert!(stream_err.is_err(), "oversized streaming body must fail");

    let not_found_err = tauri::async_runtime::block_on(async {
        let resp = test_client.get(format!("{base}/404")).send().await.unwrap();
        read_bounded_response(resp, 16).await
    });
    assert!(not_found_err.is_err(), "HTTP 404 must fail");

    server.join().expect("server thread join");
}

#[test]
fn publisher_manifest_signed_by_locked_tauri_cli_integrates_with_updater_client() {
    let tmp = TempDirGuard::new("publisher-integration");
    let fixture_dir = tmp.path.join("fixture");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri must live under repository root");
    let fixture_script = repo_root
        .join("tests")
        .join("fixtures")
        .join("generate-updater-fixture.mjs");
    let tauri_cli = repo_root
        .join("node_modules")
        .join("@tauri-apps")
        .join("cli")
        .join("tauri.js");

    assert!(
        fixture_script.is_file(),
        "missing publisher fixture helper at {}",
        fixture_script.display()
    );
    assert!(
        tauri_cli.is_file(),
        "locked @tauri-apps/cli not found at {}; run `npm ci` first",
        tauri_cli.display()
    );

    let output = Command::new("node")
        .arg(&fixture_script)
        .args([
            "--out-dir",
            fixture_dir
                .to_str()
                .expect("fixture path must be valid UTF-8"),
            "--version",
            "1.2.0",
            "--repo",
            "ItzEvhyx/Nimble-browser",
            "--sequence",
            "10",
            "--paused-sequence",
            "11",
            "--now",
            &TEST_NOW.to_string(),
        ])
        .env_remove("TAURI_SIGNING_PRIVATE_KEY")
        .env_remove("TAURI_SIGNING_PRIVATE_KEY_PASSWORD")
        .output()
        .expect("spawn node to generate signed publisher fixture");

    assert!(
        output.status.success(),
        "publisher fixture generator failed ({}):\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(
        !fixture_dir.join("disposable-test.key").exists(),
        "disposable private key must be deleted before client verification"
    );
    let disposable_pubkey = fs::read_to_string(fixture_dir.join("disposable-test.key.pub"))
        .expect("read disposable public key")
        .trim()
        .to_owned();

    // Ensure the test uses a disposable key, never the shipping production public key.
    let conf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json");
    let conf: Value = serde_json::from_slice(&fs::read(conf_path).expect("read tauri.conf.json"))
        .expect("parse tauri.conf.json");
    let production_pubkey = conf["plugins"]["updater"]["pubkey"]
        .as_str()
        .expect("production updater pubkey")
        .trim();
    assert_ne!(
        disposable_pubkey, production_pubkey,
        "integration test must not use production updater key"
    );

    let artifacts_dir = fixture_dir.join("artifacts");
    let manifest_bytes = fs::read(artifacts_dir.join("latest.json")).expect("read latest.json");
    let manifest_sig_bytes =
        fs::read(artifacts_dir.join("latest.json.sig")).expect("read latest.json.sig");
    let payload_bytes =
        fs::read(artifacts_dir.join("nimble-linux-x64")).expect("read linux payload");

    let paused_dir = fixture_dir.join("paused");
    let paused_manifest_bytes =
        fs::read(paused_dir.join("latest.json")).expect("read paused latest.json");
    let paused_sig_bytes =
        fs::read(paused_dir.join("latest.json.sig")).expect("read paused latest.json.sig");

    let app = build_mock_app(&disposable_pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);
    let state_path = tmp.state_path();
    let current_version = Version::new(1, 0, 9);

    // 1. Valid publisher manifest and matching payload verify without installing.
    let initial_decision = evaluate_signed_manifest(
        &manifest_bytes,
        &manifest_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW,
        &state_path,
        &updater,
    )
    .expect("valid signed publisher manifest must be accepted for newer version");

    let UpdateDecision::Available(offer) = initial_decision else {
        panic!("expected Available decision for valid newer publisher manifest");
    };
    assert_eq!(offer.update.current_version, "1.0.9");
    assert_eq!(offer.update.version, "1.2.0");
    assert_eq!(offer.update.target, TEST_TARGET);
    assert_eq!(
        offer.update.download_url.as_str(),
        "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.2.0/nimble-linux-x64"
    );
    assert_eq!(offer.approved.sequence, 10);
    assert_eq!(offer.approved.manifest_sha256, sha256_hex(&manifest_bytes));

    offer
        .update
        .verify(&payload_bytes)
        .expect("matching signed payload must verify without installing");

    let saved = load_or_init_state(&state_path).expect("load persisted updater state");
    assert_eq!(saved.last_accepted_sequence, Some(10));
    assert_eq!(
        saved.last_accepted_manifest_sha256.as_deref(),
        Some(sha256_hex(&manifest_bytes).as_str())
    );

    // Identical recheck remains valid and matches the prior approval.
    let recheck = evaluate_signed_manifest(
        &manifest_bytes,
        &manifest_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 30,
        &state_path,
        &updater,
    )
    .expect("identical recheck must be accepted");
    let UpdateDecision::Available(rechecked_offer) = recheck else {
        panic!("expected Available on identical recheck");
    };
    verify_approval_unchanged(&offer.approved, &rechecked_offer.approved)
        .expect("identical recheck must preserve approval");

    // 2. Modified payload bytes and modified manifest bytes must be rejected.
    let mut tampered_payload = payload_bytes.clone();
    tampered_payload[0] ^= 0xFF;
    assert!(
        offer.update.verify(&tampered_payload).is_err(),
        "modified payload bytes must be rejected"
    );

    let mut tampered_manifest = manifest_bytes.clone();
    tampered_manifest.push(b' ');
    let tampered_err = evaluate_signed_manifest(
        &tampered_manifest,
        &manifest_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 30,
        &state_path,
        &updater,
    )
    .err()
    .expect("modified manifest bytes must be rejected");
    assert!(
        tampered_err.to_ascii_lowercase().contains("signature"),
        "expected signature failure for modified manifest, got: {tampered_err}"
    );

    // Disposable-signed manifest must never verify under the embedded production pubkey.
    assert!(
        authenticate_manifest_bytes(&manifest_bytes, &manifest_sig_bytes, production_pubkey)
            .is_err(),
        "disposable fixture must not verify under production pubkey"
    );

    // 3. Higher-sequence paused policy latches sequence and blocks stale replay on subsequent check.
    let paused_decision = evaluate_signed_manifest(
        &paused_manifest_bytes,
        &paused_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 60,
        &state_path,
        &updater,
    )
    .expect("higher-sequence paused policy manifest must evaluate cleanly");
    assert!(
        matches!(paused_decision, UpdateDecision::Paused),
        "expected Paused decision for paused policy manifest"
    );

    let latched = load_or_init_state(&state_path).expect("reload persisted state after pause");
    assert_eq!(latched.last_accepted_sequence, Some(11));
    assert_eq!(
        latched.last_accepted_manifest_sha256.as_deref(),
        Some(sha256_hex(&paused_manifest_bytes).as_str())
    );

    // Replaying the earlier unpaused sequence 10 manifest must fail as stale.
    let replay_err = evaluate_signed_manifest(
        &manifest_bytes,
        &manifest_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 120,
        &state_path,
        &updater,
    )
    .err()
    .expect("stale unpaused manifest replay must be rejected after paused sequence latched");
    assert!(
        replay_err.contains("stale"),
        "expected stale sequence rejection on replay, got: {replay_err}"
    );

    // Subsequent check with the paused sequence 11 manifest remains cleanly paused.
    let paused_recheck = evaluate_signed_manifest(
        &paused_manifest_bytes,
        &paused_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 120,
        &state_path,
        &updater,
    )
    .expect("subsequent check of paused manifest must succeed as Paused");
    assert!(
        matches!(paused_recheck, UpdateDecision::Paused),
        "expected Paused decision on subsequent check"
    );

    // 4. Higher-sequence resumed policy (sequence 12) resumes distribution cleanly and blocks replay of paused sequence 11.
    let resumed_dir = fixture_dir.join("resumed");
    let resumed_manifest_bytes =
        fs::read(resumed_dir.join("latest.json")).expect("read resumed latest.json");
    let resumed_sig_bytes =
        fs::read(resumed_dir.join("latest.json.sig")).expect("read resumed latest.json.sig");

    let resumed_decision = evaluate_signed_manifest(
        &resumed_manifest_bytes,
        &resumed_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 180,
        &state_path,
        &updater,
    )
    .expect("resumed policy manifest with higher sequence must be accepted");
    let UpdateDecision::Available(resumed_offer) = resumed_decision else {
        panic!("expected Available decision for resumed policy manifest");
    };
    assert_eq!(resumed_offer.approved.sequence, 12);
    assert_eq!(resumed_offer.update.version, "1.2.0");
    resumed_offer
        .update
        .verify(&payload_bytes)
        .expect("matching signed payload must still verify after resume");

    let paused_replay_err = evaluate_signed_manifest(
        &paused_manifest_bytes,
        &paused_sig_bytes,
        &disposable_pubkey,
        &current_version,
        TEST_NOW + 240,
        &state_path,
        &updater,
    )
    .err()
    .expect("replaying paused sequence 11 after resumed sequence 12 must fail as stale");
    assert!(
        paused_replay_err.contains("stale"),
        "expected stale sequence rejection for paused replay, got: {paused_replay_err}"
    );

    // 5. Expiry renewal: after 31 days, resumed sequence 12 is expired, while renewed sequence 13 is accepted
    //    and persists across a fresh Updater instance (simulated restart).
    let after_initial_expiry = TEST_NOW + 31 * 86_400;
    let expired_err = evaluate_signed_manifest(
        &resumed_manifest_bytes,
        &resumed_sig_bytes,
        &disposable_pubkey,
        &current_version,
        after_initial_expiry,
        &state_path,
        &updater,
    )
    .err()
    .expect("expired resumed manifest must be rejected after TTL");
    assert!(
        expired_err.to_ascii_lowercase().contains("expired"),
        "expected expiry rejection, got: {expired_err}"
    );

    let renewed_dir = fixture_dir.join("renewed");
    let renewed_manifest_bytes =
        fs::read(renewed_dir.join("latest.json")).expect("read renewed latest.json");
    let renewed_sig_bytes =
        fs::read(renewed_dir.join("latest.json.sig")).expect("read renewed latest.json.sig");

    let renewed_decision = evaluate_signed_manifest(
        &renewed_manifest_bytes,
        &renewed_sig_bytes,
        &disposable_pubkey,
        &current_version,
        after_initial_expiry,
        &state_path,
        &updater,
    )
    .expect("renewed manifest with higher sequence and extended TTL must be accepted");
    let UpdateDecision::Available(renewed_offer) = renewed_decision else {
        panic!("expected Available decision for renewed manifest");
    };
    assert_eq!(renewed_offer.approved.sequence, 13);
    renewed_offer
        .update
        .verify(&payload_bytes)
        .expect("payload must verify under renewed manifest");

    // Simulate application restart with a fresh mock App and Updater reading the same persisted state_path.
    let restarted_app = build_mock_app(&disposable_pubkey, "1.0.9", TEST_TARGET);
    let restarted_updater = build_test_updater(&restarted_app);
    let post_restart_state =
        load_or_init_state(&state_path).expect("persisted updater state must survive restart");
    assert_eq!(post_restart_state.last_accepted_sequence, Some(13));
    assert_eq!(
        post_restart_state.last_accepted_manifest_sha256.as_deref(),
        Some(sha256_hex(&renewed_manifest_bytes).as_str())
    );

    // 6. Next automated release (1.2.1) built with raw sequence 12 + --min-sequence 13 emits sequence 14,
    //    proving NIMBLE_MIN_SEQUENCE prevents sequence regression after manual renewals.
    let next_release_dir = fixture_dir.join("next-release");
    let next_manifest_bytes =
        fs::read(next_release_dir.join("latest.json")).expect("read next-release latest.json");
    let next_sig_bytes = fs::read(next_release_dir.join("latest.json.sig"))
        .expect("read next-release latest.json.sig");
    let next_payload_bytes =
        fs::read(next_release_dir.join("nimble-linux-x64")).expect("read next-release payload");

    let next_decision = evaluate_signed_manifest(
        &next_manifest_bytes,
        &next_sig_bytes,
        &disposable_pubkey,
        &current_version,
        after_initial_expiry + 60,
        &state_path,
        &restarted_updater,
    )
    .expect("next automated release honoring min-sequence floor must be accepted after restart");
    let UpdateDecision::Available(next_offer) = next_decision else {
        panic!("expected Available decision for next automated release");
    };
    assert_eq!(next_offer.update.version, "1.2.1");
    assert_eq!(
        next_offer.approved.sequence, 14,
        "min-sequence floor (13) must force next release sequence to 14 despite lower run_number (12)"
    );
    next_offer
        .update
        .verify(&next_payload_bytes)
        .expect("next release signed payload must verify");
    assert!(
        next_offer.update.verify(&payload_bytes).is_err(),
        "older release payload must be rejected against next release signature"
    );

    // Once running 1.2.1, replaying 1.2.0 renewed manifest is rejected as older version / stale sequence.
    let upgraded_app = build_mock_app(&disposable_pubkey, "1.2.1", TEST_TARGET);
    let upgraded_updater = build_test_updater(&upgraded_app);
    let upgraded_version = Version::new(1, 2, 1);
    let downgrade_err = evaluate_signed_manifest(
        &renewed_manifest_bytes,
        &renewed_sig_bytes,
        &disposable_pubkey,
        &upgraded_version,
        after_initial_expiry + 120,
        &state_path,
        &upgraded_updater,
    )
    .err()
    .expect("downgrade to 1.2.0 after running 1.2.1 must be rejected");
    assert!(
        downgrade_err.to_ascii_lowercase().contains("older"),
        "expected older-version downgrade rejection, got: {downgrade_err}"
    );
}

#[test]
fn signed_manifest_extension_killswitch_persists_blocks_replay_and_clears_on_newer_sequence() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let tmp = TempDirGuard::new("ext-killswitch");
    let state_path = tmp.state_path();
    let app_dir = state_path.parent().expect("state parent");
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);
    let current = Version::new(1, 0, 9);

    let pkg_sig = key.sign_b64(b"pkg", "nimble.tar.gz", Some("1.0.9"));

    // 1. Signed manifest (seq=1) for same version enables kill-switch for `bettermarks`.
    let disable_manifest = serde_json::to_vec(&json!({
        "version": "1.0.9",
        "pub_date": "2026-12-20T00:00:00Z",
        "notes": "Emergency extension kill-switch",
        "sequence": 1,
        "expires": TEST_NOW + 3600,
        "rollout": 100,
        "paused": false,
        "disabledExtensions": ["bettermarks"],
        "platforms": {
            TEST_TARGET: {
                "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/nimble.tar.gz",
                "signature": pkg_sig
            }
        }
    }))
    .unwrap();
    let disable_sig = key.sign_b64(&disable_manifest, "latest.json", Some("1.0.9"));

    let decision = evaluate_signed_manifest(
        &disable_manifest,
        disable_sig.as_bytes(),
        &pubkey,
        &current,
        TEST_NOW,
        &state_path,
        &updater,
    )
    .expect("signed kill-switch manifest must be accepted");
    assert!(matches!(decision, UpdateDecision::SameVersion));
    assert_eq!(
        load_disabled_extensions(app_dir),
        vec!["bettermarks".to_string()],
        "kill-switch must persist across restarts in updater-state.json"
    );

    // 2. Signed manifest (seq=2) clears kill-switch.
    let clear_manifest = serde_json::to_vec(&json!({
        "version": "1.0.9",
        "pub_date": "2026-12-20T00:10:00Z",
        "notes": "Re-enable patched extension",
        "sequence": 2,
        "expires": TEST_NOW + 7200,
        "rollout": 100,
        "paused": false,
        "disabledExtensions": [],
        "platforms": {
            TEST_TARGET: {
                "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.0.9/nimble.tar.gz",
                "signature": pkg_sig
            }
        }
    }))
    .unwrap();
    let clear_sig = key.sign_b64(&clear_manifest, "latest.json", Some("1.0.9"));

    evaluate_signed_manifest(
        &clear_manifest,
        clear_sig.as_bytes(),
        &pubkey,
        &current,
        TEST_NOW + 60,
        &state_path,
        &updater,
    )
    .expect("newer signed manifest clearing kill-switch must be accepted");
    assert!(load_disabled_extensions(app_dir).is_empty());

    // 3. Replaying old seq=1 manifest must fail closed and NOT re-trigger kill-switch.
    assert!(
        evaluate_signed_manifest(
            &disable_manifest,
            disable_sig.as_bytes(),
            &pubkey,
            &current,
            TEST_NOW + 120,
            &state_path,
            &updater,
        )
        .is_err()
    );
    assert!(load_disabled_extensions(app_dir).is_empty());
}

#[test]
fn phase11_manifest_schema_and_boundary_property_contracts() {
    let key = EphemeralMinisignKey::generate();
    let pubkey = key.pubkey_b64();
    let payload = b"phase11-synthetic-package";
    let pkg_sig = key.sign_b64(payload, "nimble-linux-x64", Some("1.2.0"));
    let signed_ver = Version::new(1, 2, 0);

    // 1. Invalid JSON roots, non-UTF8 bytes, and malformed JSON fail closed cleanly.
    for raw in [
        b"".as_slice(),
        b"null",
        b"[]",
        b"123",
        b"\"string\"",
        b"{invalid",
        &[0xff, 0xfe, 0xfd],
    ] {
        assert!(
            parse_and_validate_manifest(raw, &signed_ver).is_err(),
            "malformed manifest input must be rejected"
        );
    }

    // 2. Boundary schema rejections: empty platforms, invalid platform key, invalid pub_date,
    //    expires == 0, sequence == 0, rollout == 101, invalid disabledExtensions.
    let valid_platform = json!({
        "url": "https://github.com/ItzEvhyx/Nimble-browser/releases/download/v1.2.0/nimble-linux-x64",
        "signature": pkg_sig
    });
    let invalid_cases = vec![
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 1, "expires": TEST_EXPIRES, "rollout": 100, "paused": false,
            "platforms": {}
        }),
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 1, "expires": TEST_EXPIRES, "rollout": 100, "paused": false,
            "platforms": { "Linux/Bad": valid_platform.clone() }
        }),
        json!({
            "version": "1.2.0", "pub_date": "not-an-rfc3339-date", "notes": "n",
            "sequence": 1, "expires": TEST_EXPIRES, "rollout": 100, "paused": false,
            "platforms": { TEST_TARGET: valid_platform.clone() }
        }),
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 1, "expires": 0, "rollout": 100, "paused": false,
            "platforms": { TEST_TARGET: valid_platform.clone() }
        }),
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 0, "expires": TEST_EXPIRES, "rollout": 100, "paused": false,
            "platforms": { TEST_TARGET: valid_platform.clone() }
        }),
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 1, "expires": TEST_EXPIRES, "rollout": 101, "paused": false,
            "platforms": { TEST_TARGET: valid_platform.clone() }
        }),
        json!({
            "version": "1.2.0", "pub_date": "2026-12-20T00:00:00Z", "notes": "n",
            "sequence": 1, "expires": TEST_EXPIRES, "rollout": 100, "paused": false,
            "disabledExtensions": ["../invalid/ext"],
            "platforms": { TEST_TARGET: valid_platform.clone() }
        }),
    ];
    for (idx, case) in invalid_cases.into_iter().enumerate() {
        let bytes = serde_json::to_vec(&case).unwrap();
        assert!(
            parse_and_validate_manifest(&bytes, &signed_ver).is_err(),
            "invalid schema case #{idx} must be rejected"
        );
    }

    // 3. Exact expiry boundary (`now >= expires` rejected; `now == expires - 1` accepted).
    let app = build_mock_app(&pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);
    let current = Version::new(1, 0, 9);
    let (m_bytes, m_sig) =
        synthetic_manifest_json(&key, "1.2.0", u64::MAX, TEST_EXPIRES, 100, false, payload);
    let tmp_exp = TempDirGuard::new("p11-expiry");
    assert!(
        evaluate_signed_manifest(
            &m_bytes,
            &m_sig,
            &pubkey,
            &current,
            TEST_EXPIRES,
            &tmp_exp.state_path(),
            &updater,
        )
        .is_err(),
        "manifest with now == expires must be rejected"
    );
    assert!(
        evaluate_signed_manifest(
            &m_bytes,
            &m_sig,
            &pubkey,
            &current,
            TEST_EXPIRES + 1,
            &tmp_exp.state_path(),
            &updater,
        )
        .is_err(),
        "manifest with now > expires must be rejected"
    );
    let ok_before = evaluate_signed_manifest(
        &m_bytes,
        &m_sig,
        &pubkey,
        &current,
        TEST_EXPIRES - 1,
        &tmp_exp.state_path(),
        &updater,
    )
    .expect("manifest with now == expires - 1 and sequence == u64::MAX must be accepted");
    assert!(matches!(ok_before, UpdateDecision::Available(_)));

    // 4. Deterministic rollout boundary property across rollout 0, 1, 50, 99, 100.
    for (bucket, rollout, expect_available) in [
        (0u8, 0u8, false),
        (0, 1, true),
        (1, 1, false),
        (49, 50, true),
        (50, 50, false),
        (98, 99, true),
        (99, 99, false),
        (99, 100, true),
    ] {
        let tmp_r = TempDirGuard::new("p11-rollout");
        write_state_with_bucket(&tmp_r.state_path(), bucket, None, None);
        let (r_bytes, r_sig) =
            synthetic_manifest_json(&key, "1.2.0", 5, TEST_EXPIRES, rollout, false, payload);
        let decision = evaluate_signed_manifest(
            &r_bytes,
            &r_sig,
            &pubkey,
            &current,
            TEST_NOW,
            &tmp_r.state_path(),
            &updater,
        )
        .expect("valid rollout manifest evaluates cleanly");
        assert_eq!(
            matches!(decision, UpdateDecision::Available(_)),
            expect_available,
            "bucket={bucket}, rollout={rollout}"
        );
    }
}

#[test]
fn phase11_offline_loopback_updater_service_contract_headers_and_rejection() {
    ensure_rustls_provider();
    // Offline loopback contract test (distinct from external/live server scanning).
    // Verifies bounded HTTP reader exact limits, status-code rejection, and header hygiene.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback updater contract server");
    let addr = listener.local_addr().unwrap();

    let server = std::thread::spawn(move || {
        let mut observed_requests = Vec::new();
        for case in 0..7 {
            let (mut socket, _) = listener.accept().expect("accept loopback client");
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut req_headers = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                req_headers.push(line.trim_end().to_owned());
            }
            observed_requests.push(req_headers);

            match case {
                0 => {
                    // Exact MAX_MANIFEST_BYTES boundary accepted.
                    let body = "m".repeat(MAX_MANIFEST_BYTES);
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                1 => {
                    // MAX_MANIFEST_BYTES + 1 rejected.
                    let body = "m".repeat(MAX_MANIFEST_BYTES + 1);
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                2 => {
                    // Exact MAX_SIGNATURE_BYTES boundary accepted.
                    let body = "s".repeat(MAX_SIGNATURE_BYTES);
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                3 => {
                    // MAX_SIGNATURE_BYTES + 1 rejected.
                    let body = "s".repeat(MAX_SIGNATURE_BYTES + 1);
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                4 => {
                    // 204 No Content rejected.
                    let _ = write!(
                        socket,
                        "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
                    );
                }
                5 => {
                    // 500 Internal Server Error rejected.
                    let _ = write!(
                        socket,
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\nConnection: close\r\n\r\nerror"
                    );
                }
                _ => {
                    // 200 OK with empty body rejected.
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                }
            }
        }
        observed_requests
    });

    ensure_rustls_provider();
    let client = reqwest::Client::builder()
        .user_agent(UPDATER_USER_AGENT)
        .build()
        .expect("build loopback test client");

    let send_case = |path: &str, accept: &'static str, max_bytes: usize| {
        let url = format!("http://{addr}{path}");
        let resp = tauri::async_runtime::block_on(
            client
                .get(&url)
                .header(ACCEPT, accept)
                .header(CACHE_CONTROL, "no-cache")
                .send(),
        )
        .expect("send loopback request");
        tauri::async_runtime::block_on(read_bounded_response(resp, max_bytes))
    };

    assert_eq!(
        send_case("/latest.json", "application/json", MAX_MANIFEST_BYTES)
            .expect("exact MAX_MANIFEST_BYTES must pass")
            .len(),
        MAX_MANIFEST_BYTES
    );
    assert!(
        send_case("/latest.json", "application/json", MAX_MANIFEST_BYTES).is_err(),
        "MAX_MANIFEST_BYTES + 1 must fail closed"
    );
    assert_eq!(
        send_case(
            "/latest.json.sig",
            "text/plain, application/octet-stream",
            MAX_SIGNATURE_BYTES
        )
        .expect("exact MAX_SIGNATURE_BYTES must pass")
        .len(),
        MAX_SIGNATURE_BYTES
    );
    assert!(
        send_case(
            "/latest.json.sig",
            "text/plain, application/octet-stream",
            MAX_SIGNATURE_BYTES
        )
        .is_err(),
        "MAX_SIGNATURE_BYTES + 1 must fail closed"
    );
    assert!(send_case("/no-content", "application/json", MAX_MANIFEST_BYTES).is_err());
    assert!(send_case("/server-error", "application/json", MAX_MANIFEST_BYTES).is_err());
    assert!(send_case("/empty-ok", "application/json", MAX_MANIFEST_BYTES).is_err());

    let observed = server.join().expect("join loopback server");
    assert_eq!(observed.len(), 7);
    let first_headers = observed[0].join("\n").to_ascii_lowercase();
    assert!(first_headers.contains("user-agent: nimble-updater"));
    assert!(first_headers.contains("accept: application/json"));
    assert!(first_headers.contains("cache-control: no-cache"));
}

#[test]
fn phase12_emergency_patch_runbook_dry_run_end_to_end() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri parent is repo root");
    let dry_run_script = repo_root
        .join("scripts")
        .join("dry-run-emergency-patch.mjs");
    assert!(
        dry_run_script.is_file(),
        "emergency patch dry-run script missing at {}",
        dry_run_script.display()
    );

    let tmp = TempDirGuard::new("p12-emergency-dryrun");
    let out_dir = tmp.path.join("dryrun");
    let output = Command::new("node")
        .arg(&dry_run_script)
        .args([
            "--out-dir",
            out_dir.to_str().expect("out_dir UTF-8"),
            "--base-version",
            "1.0.9",
            "--patch-version",
            "1.0.10",
            "--base-sequence",
            "20",
            "--now",
            &TEST_NOW.to_string(),
        ])
        .env_remove("TAURI_SIGNING_PRIVATE_KEY")
        .env_remove("TAURI_SIGNING_PRIVATE_KEY_PASSWORD")
        .env_remove("GPG_PRIVATE_KEY")
        .env_remove("GPG_PASSPHRASE")
        .output()
        .expect("spawn emergency patch dry-run script");

    assert!(
        output.status.success(),
        "emergency-patch dry run failed ({}):\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(
        !out_dir.join(".disposable-minisign.key").exists(),
        "disposable minisign private key must be deleted before client checks"
    );
    assert!(
        !out_dir.join(".disposable-gnupg").exists(),
        "disposable GPG home must be deleted before client checks"
    );

    let disposable_pubkey = fs::read_to_string(out_dir.join("disposable.pub"))
        .expect("read disposable public key")
        .trim()
        .to_owned();

    let baseline_manifest = fs::read(out_dir.join("baseline/latest.json")).expect("baseline json");
    let baseline_sig = fs::read(out_dir.join("baseline/latest.json.sig")).expect("baseline sig");
    let baseline_payload =
        fs::read(out_dir.join("baseline/nimble-linux-x64")).expect("baseline payload");

    let containment_manifest =
        fs::read(out_dir.join("containment/latest.json")).expect("containment json");
    let containment_sig =
        fs::read(out_dir.join("containment/latest.json.sig")).expect("containment sig");

    let patch_manifest = fs::read(out_dir.join("patch/latest.json")).expect("patch json");
    let patch_sig = fs::read(out_dir.join("patch/latest.json.sig")).expect("patch sig");
    let patch_payload = fs::read(out_dir.join("patch/nimble-linux-x64")).expect("patch payload");

    let state_path = tmp.state_path();
    let app_dir = state_path.parent().expect("state parent dir");
    let app = build_mock_app(&disposable_pubkey, "1.0.9", TEST_TARGET);
    let updater = build_test_updater(&app);
    let base_ver = Version::new(1, 0, 9);

    // 1. Client at 1.0.9 accepts baseline manifest (SameVersion, seq=20, no disabled extensions).
    let baseline_decision = evaluate_signed_manifest(
        &baseline_manifest,
        &baseline_sig,
        &disposable_pubkey,
        &base_ver,
        TEST_NOW + 60,
        &state_path,
        &updater,
    )
    .expect("baseline signed manifest must be accepted");
    assert!(matches!(baseline_decision, UpdateDecision::SameVersion));
    assert!(load_disabled_extensions(app_dir).is_empty());

    // 2. Immediate containment manifest (seq=21, paused=true, disabledExtensions=["bettermarks"])
    //    latches pause + extension kill-switch and blocks stale seq=20 replay.
    let containment_decision = evaluate_signed_manifest(
        &containment_manifest,
        &containment_sig,
        &disposable_pubkey,
        &base_ver,
        TEST_NOW + 360,
        &state_path,
        &updater,
    )
    .expect("containment manifest must be accepted");
    assert!(matches!(containment_decision, UpdateDecision::Paused));
    assert_eq!(
        load_disabled_extensions(app_dir),
        vec!["bettermarks".to_string()]
    );
    assert!(
        evaluate_signed_manifest(
            &baseline_manifest,
            &baseline_sig,
            &disposable_pubkey,
            &base_ver,
            TEST_NOW + 420,
            &state_path,
            &updater,
        )
        .is_err(),
        "replaying pre-containment seq=20 manifest must fail closed"
    );
    assert_eq!(
        load_disabled_extensions(app_dir),
        vec!["bettermarks".to_string()],
        "failed replay must not clear latched extension kill-switch"
    );

    // 3. Simulated restart preserves seq=21 and kill-switch, then emergency patch v1.0.10
    //    (effective seq=22 via NIMBLE_MIN_SEQUENCE=21) is accepted, verifies payload signature,
    //    rejects tampered/old payloads, and clears disabledExtensions=[].
    let restarted_app = build_mock_app(&disposable_pubkey, "1.0.9", TEST_TARGET);
    let restarted_updater = build_test_updater(&restarted_app);
    let patch_decision = evaluate_signed_manifest(
        &patch_manifest,
        &patch_sig,
        &disposable_pubkey,
        &base_ver,
        TEST_NOW + 3660,
        &state_path,
        &restarted_updater,
    )
    .expect("signed emergency patch v1.0.10 must be accepted after containment");
    let UpdateDecision::Available(patch_offer) = patch_decision else {
        panic!("expected Available decision for emergency patch v1.0.10");
    };
    assert_eq!(patch_offer.update.version, "1.0.10");
    assert_eq!(patch_offer.approved.sequence, 22);
    assert!(
        load_disabled_extensions(app_dir).is_empty(),
        "emergency patch manifest must clear disabledExtensions back to empty"
    );
    patch_offer
        .update
        .verify(&patch_payload)
        .expect("emergency patch payload signature must verify");
    assert!(
        patch_offer.update.verify(&baseline_payload).is_err(),
        "older baseline payload must be rejected against patch signature"
    );

    // 4. After upgrading to 1.0.10, replaying containment (1.0.9, seq=21) fails closed as downgrade.
    let upgraded_app = build_mock_app(&disposable_pubkey, "1.0.10", TEST_TARGET);
    let upgraded_updater = build_test_updater(&upgraded_app);
    let patch_ver = Version::new(1, 0, 10);
    let downgrade_err = evaluate_signed_manifest(
        &containment_manifest,
        &containment_sig,
        &disposable_pubkey,
        &patch_ver,
        TEST_NOW + 3720,
        &state_path,
        &upgraded_updater,
    )
    .err()
    .expect("downgrade back to 1.0.9 after installing 1.0.10 must fail closed");
    assert!(
        downgrade_err.to_ascii_lowercase().contains("older"),
        "expected older-version downgrade error, got: {downgrade_err}"
    );
}
