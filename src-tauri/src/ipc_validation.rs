//! Hostile-renderer IPC input validation for Nimble Browser.
//!
//! Treats every message arriving from a web content renderer (`WebKitWebProcess`,
//! `WebView2`, or `WKWebView`) and every IPC parameter crossing into the privileged
//! browser process as untrusted and potentially attacker-controlled.

use serde::Deserialize;
use url::Url;

use crate::tab_layout::site_origin;

pub const MAX_SPELL_IPC_BYTES: usize = 32 * 1024;
pub const MAX_SPELL_WORD_CHARS: usize = 128;
pub const MAX_SPELL_SELECTION_CHARS: usize = 4_096;
pub const MAX_SPELL_WORDS_PER_BATCH: usize = 256;

pub const MAX_ZOOM_IPC_BYTES: usize = 16;

pub const MAX_AUTH_IPC_BYTES: usize = 16 * 1024;
pub const MAX_AUTH_IDENTITY_CHARS: usize = 256;
pub const MAX_AUTH_PASSWORD_CHARS: usize = 4_096;
pub const MAX_AUTH_SITE_NAME_CHARS: usize = 128;

pub const MAX_SHIELDS_IPC_BYTES: usize = 2_048;
pub const MAX_SHIELDS_COSMETIC_IPC_BYTES: usize = 16 * 1024;
pub const MAX_SHIELDS_DOMAIN_LEN: usize = 128;
pub const MAX_COSMETIC_TOKENS_PER_BATCH: usize = 128;
pub const MAX_COSMETIC_TOKEN_LEN: usize = 128;

pub const MAX_ADDRESS_INPUT_BYTES: usize = 8 * 1024;
pub const MAX_SUGGESTION_QUERY_BYTES: usize = 512;
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 1024 * 1024;
pub const MAX_CUSTOM_FILTER_RULES_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedSpellMsg {
    Context {
        word: String,
        editable: bool,
        selection: String,
    },
    Check {
        seq: u64,
        words: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedAuthCapture {
    pub origin: String,
    pub url: String,
    pub username: String,
    pub email: String,
    pub password: String,
    pub site_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidatedShieldsMsg {
    Url(String),
    Domain(String),
    CosmeticLookup {
        seq: u64,
        classes: Vec<String>,
        ids: Vec<String>,
    },
}

fn truncate_clean_chars(raw: &str, max_chars: usize, strip_newlines: bool) -> String {
    raw.chars()
        .filter(|&c| {
            if strip_newlines && matches!(c, '\r' | '\n') {
                return false;
            }
            !c.is_control() || matches!(c, '\n' | '\t')
        })
        .take(max_chars)
        .collect()
}

/// Validates and bounds a `nimbleSpell` message received from a web content renderer.
/// Rejects oversized payloads, malformed JSON, and excessive word batches.
pub fn parse_hostile_spell_ipc(raw: &str) -> Option<ValidatedSpellMsg> {
    if raw.is_empty() || raw.len() > MAX_SPELL_IPC_BYTES {
        return None;
    }

    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "kebab-case")]
    enum RawSpellMsg {
        Context {
            #[serde(default)]
            word: String,
            #[serde(default)]
            editable: bool,
            #[serde(default)]
            selection: String,
        },
        Check {
            seq: u64,
            words: Vec<String>,
        },
    }

    let parsed: RawSpellMsg = serde_json::from_str(raw).ok()?;
    match parsed {
        RawSpellMsg::Context {
            word,
            editable,
            selection,
        } => Some(ValidatedSpellMsg::Context {
            word: truncate_clean_chars(word.trim(), MAX_SPELL_WORD_CHARS, true),
            editable,
            selection: truncate_clean_chars(&selection, MAX_SPELL_SELECTION_CHARS, false),
        }),
        RawSpellMsg::Check { seq, words } => {
            let mut clean_words = Vec::with_capacity(words.len().min(MAX_SPELL_WORDS_PER_BATCH));
            for w in words.into_iter().take(MAX_SPELL_WORDS_PER_BATCH) {
                let cleaned = truncate_clean_chars(w.trim(), MAX_SPELL_WORD_CHARS, true);
                if !cleaned.is_empty() {
                    clean_words.push(cleaned);
                }
            }
            Some(ValidatedSpellMsg::Check {
                seq,
                words: clean_words,
            })
        }
    }
}

/// Validates a `nimbleZoom` message received from a web content renderer.
/// Rejects non-active tabs, oversized strings, and unknown commands.
pub fn parse_hostile_zoom_ipc(raw: &str, is_active_tab: bool) -> Option<&'static str> {
    if !is_active_tab || raw.is_empty() || raw.len() > MAX_ZOOM_IPC_BYTES {
        return None;
    }
    match raw.trim() {
        "in" => Some("in"),
        "out" => Some("out"),
        "reset" => Some("reset"),
        _ => None,
    }
}

/// Validates a `nimbleAuth` credential-capture message from a web content renderer.
///
/// Security guarantees:
/// - Rejects messages from non-active background tabs so they cannot hijack the active window.
/// - Anchors `origin` and `url` strictly to the browser-process `committed_tab_url`; rejects
///   any renderer-supplied `url` whose origin differs (blocking cross-origin credential spoofing).
/// - Enforces strict length bounds on payload, identity fields, password, and site name.
pub fn parse_hostile_auth_ipc(
    raw: &str,
    committed_tab_url: &str,
    is_active_tab: bool,
) -> Option<ValidatedAuthCapture> {
    if !is_active_tab || raw.is_empty() || raw.len() > MAX_AUTH_IPC_BYTES {
        return None;
    }

    let committed_origin = site_origin(committed_tab_url)?;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawCapturedCred {
        #[serde(default)]
        username: String,
        #[serde(default)]
        email: String,
        password: String,
        #[serde(default)]
        url: String,
        #[serde(default)]
        site_name: String,
    }

    let cred: RawCapturedCred = serde_json::from_str(raw).ok()?;

    // If the renderer claimed a URL, it MUST match the browser-process committed origin.
    if !cred.url.trim().is_empty() {
        let claimed_origin = site_origin(cred.url.trim())?;
        if !claimed_origin.eq_ignore_ascii_case(&committed_origin) {
            return None;
        }
    }

    if cred.password.is_empty() || cred.password.chars().count() > MAX_AUTH_PASSWORD_CHARS {
        return None;
    }

    let username = truncate_clean_chars(cred.username.trim(), MAX_AUTH_IDENTITY_CHARS, true);
    let email = truncate_clean_chars(cred.email.trim(), MAX_AUTH_IDENTITY_CHARS, true);
    if username.is_empty() && email.is_empty() {
        return None;
    }

    let site_name_clean =
        truncate_clean_chars(cred.site_name.trim(), MAX_AUTH_SITE_NAME_CHARS, true);
    let site_name = (!site_name_clean.is_empty()).then_some(site_name_clean);

    Some(ValidatedAuthCapture {
        origin: committed_origin,
        url: committed_tab_url.to_string(),
        username,
        email,
        password: cred.password,
        site_name,
    })
}

fn is_valid_shields_domain(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SHIELDS_DOMAIN_LEN {
        return false;
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.contains("..") {
        return false;
    }
    if !trimmed.contains('.') {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

fn is_valid_cosmetic_token(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_COSMETIC_TOKEN_LEN
        && raw.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// Validates a `nimbleShields` message received from a web content renderer.
/// Enforces payload size bounds and strict URL/hostname/cosmetic-token syntax.
pub fn parse_hostile_shields_ipc(raw: &str) -> Option<ValidatedShieldsMsg> {
    if raw.is_empty() {
        return None;
    }
    let clean = raw.trim();
    if let Some(json_str) = clean.strip_prefix("cosmetic:") {
        if clean.len() > MAX_SHIELDS_COSMETIC_IPC_BYTES {
            return None;
        }
        #[derive(Deserialize)]
        struct RawCosmeticLookup {
            #[serde(default)]
            seq: u64,
            #[serde(default)]
            classes: Vec<String>,
            #[serde(default)]
            ids: Vec<String>,
        }
        let parsed: RawCosmeticLookup = serde_json::from_str(json_str.trim()).ok()?;
        let classes: Vec<String> = parsed
            .classes
            .into_iter()
            .take(MAX_COSMETIC_TOKENS_PER_BATCH)
            .filter(|s| is_valid_cosmetic_token(s))
            .collect();
        let ids: Vec<String> = parsed
            .ids
            .into_iter()
            .take(MAX_COSMETIC_TOKENS_PER_BATCH)
            .filter(|s| is_valid_cosmetic_token(s))
            .collect();
        if classes.is_empty() && ids.is_empty() {
            return None;
        }
        return Some(ValidatedShieldsMsg::CosmeticLookup {
            seq: parsed.seq,
            classes,
            ids,
        });
    }
    if raw.len() > MAX_SHIELDS_IPC_BYTES {
        return None;
    }
    if let Some(url_str) = clean.strip_prefix("url:") {
        let trimmed = url_str.trim();
        let parsed = Url::parse(trimmed).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return None;
        }
        return Some(ValidatedShieldsMsg::Url(trimmed.to_string()));
    }
    let domain_candidate = clean.strip_prefix("domain:").unwrap_or(clean).trim();
    if is_valid_shields_domain(domain_candidate) {
        return Some(ValidatedShieldsMsg::Domain(
            domain_candidate.to_ascii_lowercase(),
        ));
    }
    None
}

/// Validates that a string parameter crossing into a privileged Tauri command is within
/// `max_bytes` and contains no NUL bytes.
pub fn validate_ipc_text_bound(input: &str, max_bytes: usize, label: &str) -> Result<(), String> {
    if input.len() > max_bytes {
        return Err(format!(
            "{label} exceeds maximum length ({max_bytes} bytes)"
        ));
    }
    if input.bytes().any(|b| b == 0) {
        return Err(format!("{label} contains forbidden NUL byte"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_auth_ipc_blocks_cross_origin_spoofing_background_tabs_and_oversized_payloads() {
        // Cross-origin spoofing attempt: tab is on evil.example, renderer claims bank.example.
        let spoof = r#"{"username":"alice","password":"pw","url":"https://bank.example/login","siteName":"Bank"}"#;
        assert!(
            parse_hostile_auth_ipc(spoof, "https://evil.example/phish", true).is_none(),
            "cross-origin URL claim from hostile renderer must be rejected"
        );

        // Background tab attempt must be rejected even if same-origin.
        let valid_same_origin = r#"{"username":"alice","password":"pw","url":"https://app.example/login","siteName":"App"}"#;
        assert!(
            parse_hostile_auth_ipc(valid_same_origin, "https://app.example/login", false).is_none(),
            "background tab must not trigger save-password prompt"
        );

        // Internal or non-http(s) committed URL must be rejected.
        assert!(parse_hostile_auth_ipc(valid_same_origin, "about:settings", true).is_none());
        assert!(parse_hostile_auth_ipc(valid_same_origin, "file:///etc/passwd", true).is_none());

        // Oversized payload & oversized password rejected.
        let huge_pw = format!(
            r#"{{"username":"a","password":"{}"}}"#,
            "p".repeat(MAX_AUTH_PASSWORD_CHARS + 1)
        );
        assert!(parse_hostile_auth_ipc(&huge_pw, "https://app.example/", true).is_none());

        let huge_payload = "x".repeat(MAX_AUTH_IPC_BYTES + 1);
        assert!(parse_hostile_auth_ipc(&huge_payload, "https://app.example/", true).is_none());

        // Malformed JSON / empty identity / empty password rejected without panic.
        assert!(parse_hostile_auth_ipc("{not json", "https://app.example/", true).is_none());
        assert!(
            parse_hostile_auth_ipc(
                r#"{"username":"","email":"","password":"pw"}"#,
                "https://app.example/",
                true
            )
            .is_none()
        );
        assert!(
            parse_hostile_auth_ipc(
                r#"{"username":"alice","password":""}"#,
                "https://app.example/",
                true
            )
            .is_none()
        );

        // Valid same-origin active-tab capture succeeds and anchors to committed URL.
        let ok = parse_hostile_auth_ipc(valid_same_origin, "https://app.example/signin", true)
            .expect("valid same-origin capture");
        assert_eq!(ok.origin, "https://app.example");
        assert_eq!(ok.url, "https://app.example/signin");
        assert_eq!(ok.username, "alice");
        assert_eq!(ok.site_name.as_deref(), Some("App"));
    }

    #[test]
    fn hostile_spell_ipc_bounds_payload_word_batch_and_strings() {
        // Huge payload rejected.
        let huge = "a".repeat(MAX_SPELL_IPC_BYTES + 1);
        assert!(parse_hostile_spell_ipc(&huge).is_none());

        // Malformed JSON rejected.
        assert!(parse_hostile_spell_ipc("{\"kind\":\"unknown\"}").is_none());

        // Huge batch truncated to MAX_SPELL_WORDS_PER_BATCH.
        let words: Vec<String> = (0..500).map(|i| format!("word{i}")).collect();
        let raw = serde_json::json!({ "kind": "check", "seq": 7, "words": words }).to_string();
        let parsed = parse_hostile_spell_ipc(&raw).expect("valid bounded batch");
        let ValidatedSpellMsg::Check { seq, words: out } = parsed else {
            panic!("expected Check");
        };
        assert_eq!(seq, 7);
        assert_eq!(out.len(), MAX_SPELL_WORDS_PER_BATCH);

        // Context strips control characters and caps lengths.
        let ctx_raw = serde_json::json!({
            "kind": "context",
            "word": format!("he\x00llo\n{}", "x".repeat(200)),
            "editable": true,
            "selection": "s".repeat(MAX_SPELL_SELECTION_CHARS + 50),
        })
        .to_string();
        let ctx = parse_hostile_spell_ipc(&ctx_raw).expect("bounded context");
        let ValidatedSpellMsg::Context {
            word, selection, ..
        } = ctx
        else {
            panic!("expected Context");
        };
        assert_eq!(word.chars().count(), MAX_SPELL_WORD_CHARS);
        assert!(!word.contains('\0'));
        assert!(!word.contains('\n'));
        assert_eq!(selection.chars().count(), MAX_SPELL_SELECTION_CHARS);
    }

    #[test]
    fn hostile_zoom_and_shields_ipc_reject_invalid_and_oversized_messages() {
        assert_eq!(parse_hostile_zoom_ipc("in", true), Some("in"));
        assert_eq!(parse_hostile_zoom_ipc("in", false), None);
        assert_eq!(parse_hostile_zoom_ipc("exec", true), None);
        assert_eq!(parse_hostile_zoom_ipc(&"in".repeat(20), true), None);

        assert_eq!(
            parse_hostile_shields_ipc("domain:Tracker.Example"),
            Some(ValidatedShieldsMsg::Domain("tracker.example".to_string()))
        );
        assert_eq!(
            parse_hostile_shields_ipc("url:https://ads.example/pixel.js"),
            Some(ValidatedShieldsMsg::Url(
                "https://ads.example/pixel.js".to_string()
            ))
        );
        // Reject malformed domains, XSS/HTML strings, non-http(s) URLs, and oversized payloads.
        assert!(parse_hostile_shields_ipc("domain:<script>alert(1)</script>").is_none());
        assert!(parse_hostile_shields_ipc("domain:..evil.com").is_none());
        assert!(parse_hostile_shields_ipc("url:javascript:alert(1)").is_none());
        assert!(parse_hostile_shields_ipc("url:file:///etc/passwd").is_none());
        assert!(parse_hostile_shields_ipc(&"a".repeat(MAX_SHIELDS_IPC_BYTES + 1)).is_none());

        // Cosmetic lookup: valid bounded tokens accepted, control/whitespace/oversized rejected.
        let cos_ok = parse_hostile_shields_ipc(
            r#"cosmetic:{"seq":3,"classes":["adsbygoogle","bad class","ok-ad"],"ids":["ad_1"]}"#,
        )
        .expect("valid cosmetic lookup");
        assert_eq!(
            cos_ok,
            ValidatedShieldsMsg::CosmeticLookup {
                seq: 3,
                classes: vec!["adsbygoogle".to_string(), "ok-ad".to_string()],
                ids: vec!["ad_1".to_string()],
            }
        );
        assert!(
            parse_hostile_shields_ipc(&format!(
                "cosmetic:{}",
                "x".repeat(MAX_SHIELDS_COSMETIC_IPC_BYTES + 1)
            ))
            .is_none()
        );
        assert!(parse_hostile_shields_ipc(r#"cosmetic:{"seq":1,"classes":[],"ids":[]}"#).is_none());
    }

    #[test]
    fn ipc_text_bound_rejects_oversized_and_nul_bytes() {
        assert!(validate_ipc_text_bound("https://example.com", 64, "address").is_ok());
        assert!(validate_ipc_text_bound("bad\0input", 64, "address").is_err());
        assert!(validate_ipc_text_bound(&"a".repeat(65), 64, "address").is_err());
    }
}
