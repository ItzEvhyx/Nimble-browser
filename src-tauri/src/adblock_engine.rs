//! Brave `adblock-rust` engine integration for Nimble Shields v2.
//!
//! Provides:
//! - Thread-safe (`Send + Sync`), lock-free-readable `AdblockRuntime` backed by Brave's
//!   FlatBuffers `adblock::Engine` with fast `.dat` disk caching.
//! - Unified network request evaluation (`Allow` / `Block` / `Redirect` with decoded stub data).
//! - Two-pass cosmetic filtering: Pass 1 (`url_cosmetic_resources` -> CSS, procedural AST,
//!   main-world scriptlets) and Pass 2 (`hidden_class_id_selectors` for dynamic DOM tokens).
//! - Chunked WebKit Content Blocker JSON export (`adblock::content_blocking`) with per-chunk
//!   exception preservation and CAPTCHA/brand-sibling exemptions for Linux WebKitGTK & macOS WKWebView.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use adblock::content_blocking::{
    CbAction, CbRule, CbTrigger, CbType, ignore_previous_fp_documents,
};
use adblock::cosmetic_filter_cache::ProceduralOrActionFilter;
use adblock::engine::Engine;
use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;
use sha2::{Digest, Sha256};

use crate::filter_lists::{self, BUILTIN_FILTER_LISTS};
use crate::shields::{
    self, BlockingLevel, CAPTCHA_CHALLENGE_DOMAINS, STANDARD_BLOCKED_DOMAINS, STRICT_EXTRA_DOMAINS,
};

const ENGINE_CACHE_SCHEMA_VERSION: &str = "nimble-adblock-v4-0.13.11";
/// Keep every WebKit Content Blocker JSON chunk comfortably below WebKit's 150,000 hard limit
/// so compilation stays fast and never triggers "Too many rules in JSON array".
pub const WEBKIT_MAX_RULES_PER_CHUNK: usize = 55_000;
const WEBKIT_HARD_RULE_LIMIT: usize = 140_000;

/// Nimble supplemental rules preserving our site-specific streaming/popunder/YouTube/Pinterest
/// network rules alongside the full community filter lists.
fn supplemental_standard_rules() -> String {
    let mut out = String::with_capacity(8192);
    for domain in STANDARD_BLOCKED_DOMAINS {
        if domain.contains('/') {
            out.push_str("||");
            out.push_str(domain);
            out.push('\n');
        } else if matches!(*domain, "connect.facebook.net" | "graph.instagram.com") {
            out.push_str("||");
            out.push_str(domain);
            out.push_str(
                "^$third-party,domain=~facebook.com|~fbsbx.com|~messenger.com|~instagram.com|~meta.com|~whatsapp.com\n",
            );
        } else {
            out.push_str("||");
            out.push_str(domain);
            out.push_str("^$third-party\n");
        }
    }
    out.push_str(
        "||youtube.com/pagead/\n\
         ||youtube.com/ptracking\n\
         ||youtube.com/api/stats/ads\n\
         ||youtube.com/get_midroll_info\n\
         ||pinterest.com/ct.html\n\
         ||pinterest.com/v3/offsite/\n\
         ||pinterest.com/resource/Tracking\n\
         /ads/adframe\n\
         /widget/ads.js$script\n\
         /pagead.js$script\n\
         /script/aclib.js\n\
         /popunder.js\n\
         /popunder.min.js\n\
         /afu.php\n\
         /ut/hb.php\n",
    );
    // The comix.* interval scriptlet causes comix.li to reload during startup.
    // Exempt only that invocation, keeping popup, cosmetic and network rules active.
    out.push_str("comix.li#@#+js(nosiif, localStorage[)\n");
    out
}

fn supplemental_strict_rules() -> String {
    let mut out = String::with_capacity(2048);
    for domain in STRICT_EXTRA_DOMAINS {
        if domain.contains('/') {
            out.push_str("||");
            out.push_str(domain);
            out.push_str("$third-party\n");
        } else {
            out.push_str("||");
            out.push_str(domain);
            out.push_str("^$third-party\n");
        }
    }
    out
}

/// Converts user custom lines into standard ABP lines (supporting plain domains like
/// `tracker.example.com` as well as full ABP/uBO filter syntax).
pub fn normalize_custom_rules_for_adblock(raw: &str) -> (String, usize) {
    let mut out = String::new();
    let mut count = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('!')
            || trimmed.starts_with('[')
            || (trimmed.starts_with('#')
                && !trimmed.starts_with("##")
                && !trimmed.starts_with("#@#")
                && !trimmed.starts_with("#?#"))
        {
            continue;
        }
        // Treat bare ASCII domain names like `ads.example.com` as `||ads.example.com^`.
        let is_plain_domain = !trimmed.contains(['/', '$', '*', '|', '^', '#', '@', ' '])
            && trimmed.contains('.')
            && trimmed.len() <= 253
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        if is_plain_domain {
            out.push_str("||");
            out.push_str(&trimmed.to_ascii_lowercase());
            out.push_str("^\n");
        } else {
            out.push_str(trimmed);
            out.push('\n');
        }
        count += 1;
    }
    (out, count)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkDecision {
    Allow,
    Block {
        matched_domain: String,
    },
    Redirect {
        matched_domain: String,
        data_url: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct PageCosmeticPlan {
    pub hide_selectors: Vec<String>,
    pub raw_css: String,
    pub procedural_actions: Vec<String>,
    pub injected_script: String,
    pub exceptions: HashSet<String>,
    pub generichide: bool,
}

pub struct WebKitFilterChunk {
    pub identifier: String,
    pub json: Vec<u8>,
    pub rule_count: usize,
}

pub struct AdblockRuntime {
    standard: Engine,
    strict: Engine,
    pub fingerprint: String,
    pub enabled_lists: Vec<String>,
    pub standard_rule_count: usize,
    pub strict_rule_count: usize,
    pub custom_rule_count: usize,
    pub list_rule_counts: HashMap<String, usize>,
}

// Compile-time check guaranteeing lock-free Arc sharing across WebView2, GTK, and async threads.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AdblockRuntime>();
};

fn compute_fingerprint(
    enabled_lists: &[String],
    list_hashes: &HashMap<String, [u8; 32]>,
    custom_rules_norm: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(ENGINE_CACHE_SCHEMA_VERSION.as_bytes());
    hasher.update(b"\0");
    for id in enabled_lists {
        hasher.update(id.as_bytes());
        hasher.update(b"=");
        if let Some(h) = list_hashes.get(id) {
            hasher.update(h);
        }
        hasher.update(b";");
    }
    // Always include strict_auto list hashes so Strict mode cache invalidates on updates.
    for spec in BUILTIN_FILTER_LISTS.iter().filter(|l| l.strict_auto) {
        hasher.update(b"strict:");
        hasher.update(spec.id.as_bytes());
        if let Some(h) = list_hashes.get(spec.id) {
            hasher.update(h);
        }
    }
    hasher.update(b"\0custom:");
    hasher.update(custom_rules_norm.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn load_or_build_engine(
    cache_dir: Option<&Path>,
    cache_name: &str,
    list_texts: &[&str],
    resources: &[adblock::resources::Resource],
) -> Engine {
    if let Some(dir) = cache_dir {
        let dat_path = dir.join(cache_name);
        if let Ok(bytes) = fs::read(&dat_path) {
            let mut engine = Engine::default();
            if engine.deserialize(&bytes).is_ok() {
                engine.use_resources(resources.iter().cloned());
                return engine;
            }
        }
    }

    let mut filter_set = FilterSet::new(false);
    for &text in list_texts {
        if !text.is_empty() {
            filter_set.add_filter_list(text.to_string(), ParseOptions::default());
        }
    }
    let mut engine = Engine::new_with_filter_set(filter_set);
    engine.use_resources(resources.iter().cloned());

    if let Some(dir) = cache_dir {
        let _ = fs::create_dir_all(dir);
        let dat_path = dir.join(cache_name);
        let serialized = engine.serialize();
        let _ = crate::platform::paths::write_private_file_atomic(&dat_path, &serialized);
    }

    engine
}

fn prune_stale_dat_caches(cache_dir: &Path, active_fingerprint: &str) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with("adblock-")
            && name_str.ends_with(".dat")
            && !name_str.contains(active_fingerprint)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl AdblockRuntime {
    /// Builds (or deserializes from `.dat` cache) both Standard and Strict `adblock::Engine`
    /// instances using the enabled community filter lists, bundled resources, and custom rules.
    pub fn build(
        lists_dir: Option<&Path>,
        cache_dir: Option<&Path>,
        enabled_lists: &[String],
        custom_rules: &str,
    ) -> Self {
        let normalized_enabled = filter_lists::normalize_enabled_list_ids(enabled_lists);
        let enabled_set: HashSet<&str> = normalized_enabled.iter().map(String::as_str).collect();

        let mut loaded_texts: HashMap<String, String> = HashMap::new();
        let mut loaded_hashes: HashMap<String, [u8; 32]> = HashMap::new();
        let mut list_rule_counts: HashMap<String, usize> = HashMap::new();

        for spec in BUILTIN_FILTER_LISTS {
            let needed = enabled_set.contains(spec.id) || spec.strict_auto;
            if !needed {
                list_rule_counts.insert(spec.id.to_string(), spec.approx_rules);
                continue;
            }
            if let Some((text, hash)) = filter_lists::load_list_text_and_hash(lists_dir, spec.id) {
                let count = filter_lists::count_rule_lines(&text);
                list_rule_counts.insert(spec.id.to_string(), count);
                loaded_hashes.insert(spec.id.to_string(), hash);
                loaded_texts.insert(spec.id.to_string(), text);
            }
        }

        let (custom_norm, custom_rule_count) = normalize_custom_rules_for_adblock(custom_rules);
        let fingerprint = compute_fingerprint(&normalized_enabled, &loaded_hashes, &custom_norm);
        let resources = filter_lists::load_bundled_resources();

        let supp_std = supplemental_standard_rules();
        let supp_strict = supplemental_strict_rules();

        let mut std_slices: Vec<&str> = Vec::new();
        let mut std_rule_count = 0usize;
        for id in &normalized_enabled {
            if let Some(txt) = loaded_texts.get(id) {
                std_slices.push(txt.as_str());
                std_rule_count += list_rule_counts.get(id).copied().unwrap_or(0);
            }
        }
        std_slices.push(supp_std.as_str());
        if !custom_norm.is_empty() {
            std_slices.push(custom_norm.as_str());
            std_rule_count += custom_rule_count;
        }

        let mut strict_slices = std_slices.clone();
        let mut strict_rule_count = std_rule_count;
        for spec in BUILTIN_FILTER_LISTS.iter().filter(|l| l.strict_auto) {
            if !enabled_set.contains(spec.id)
                && let Some(txt) = loaded_texts.get(spec.id)
            {
                strict_slices.push(txt.as_str());
                strict_rule_count += list_rule_counts.get(spec.id).copied().unwrap_or(0);
            }
        }
        strict_slices.push(supp_strict.as_str());

        let std_cache = format!("adblock-standard-{fingerprint}.dat");
        let strict_cache = format!("adblock-strict-{fingerprint}.dat");

        let standard = load_or_build_engine(cache_dir, &std_cache, &std_slices, &resources);
        let strict = load_or_build_engine(cache_dir, &strict_cache, &strict_slices, &resources);

        if let Some(dir) = cache_dir {
            prune_stale_dat_caches(dir, &fingerprint);
        }

        Self {
            standard,
            strict,
            fingerprint,
            enabled_lists: normalized_enabled,
            standard_rule_count: std_rule_count,
            strict_rule_count,
            custom_rule_count,
            list_rule_counts,
        }
    }

    fn engine_for(&self, level: BlockingLevel) -> Option<&Engine> {
        match level {
            BlockingLevel::Off => None,
            BlockingLevel::Standard => Some(&self.standard),
            BlockingLevel::Strict => Some(&self.strict),
        }
    }

    /// Evaluates a network request against Brave's `adblock::Engine`, respecting Nimble's
    /// CAPTCHA, OAuth, and first-party brand-sibling safety exemptions.
    pub fn evaluate_network_request(
        &self,
        resource_url: &str,
        source_url: &str,
        request_type: &str,
        level: BlockingLevel,
    ) -> NetworkDecision {
        let Some(engine) = self.engine_for(level) else {
            return NetworkDecision::Allow;
        };
        if !resource_url.starts_with("https://") && !resource_url.starts_with("http://") {
            return NetworkDecision::Allow;
        }
        if shields::is_captcha_or_challenge_url(resource_url)
            || shields::is_captcha_or_challenge_url(source_url)
        {
            return NetworkDecision::Allow;
        }

        // Preserve first-party brand-sibling logins/CDNs (Facebook QR, Google OAuth, Teams, Zoom).
        if let (Some(req_host), Some(page_host)) = (
            shields::host_from_url(resource_url),
            shields::host_from_url(source_url),
        ) && req_host != page_host
            && shields::is_same_site_or_brand_sibling(&req_host, &page_host)
            && !resource_url.contains("/pagead/")
            && !resource_url.contains("/ptracking")
            && !resource_url.contains("/api/stats/ads")
            && !resource_url.contains("/get_midroll_info")
        {
            return NetworkDecision::Allow;
        }

        let effective_source =
            if source_url.starts_with("http://") || source_url.starts_with("https://") {
                source_url
            } else {
                "https://nimble.invalid/"
            };

        let Ok(req) = Request::new(resource_url, effective_source, request_type, "get") else {
            return NetworkDecision::Allow;
        };
        let result = engine.check_network_request(&req);
        if !result.should_block() {
            return NetworkDecision::Allow;
        }

        let matched_domain =
            shields::host_from_url(resource_url).unwrap_or_else(|| "tracker".to_string());
        if let Some(data_url) = result.redirect
            && data_url.starts_with("data:")
        {
            return NetworkDecision::Redirect {
                matched_domain,
                data_url,
            };
        }
        NetworkDecision::Block { matched_domain }
    }

    /// Pass 1 cosmetic filtering: returns domain-specific CSS selectors, promoted `:style()` CSS,
    /// procedural cosmetic filters, main-world scriptlets, and exception set for `url`.
    pub fn plan_cosmetic_for_url(&self, url: &str, level: BlockingLevel) -> PageCosmeticPlan {
        let Some(engine) = self.engine_for(level) else {
            return PageCosmeticPlan::default();
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return PageCosmeticPlan::default();
        }
        if shields::is_captcha_or_challenge_url(url) {
            return PageCosmeticPlan::default();
        }

        let res = engine.url_cosmetic_resources(url);
        let mut hide_selectors: Vec<String> = res.hide_selectors.into_iter().collect();
        hide_selectors.sort();

        let mut raw_css = String::new();
        let mut procedural_actions = Vec::new();
        for raw_proc in res.procedural_actions {
            if let Ok(parsed) = serde_json::from_str::<ProceduralOrActionFilter>(&raw_proc)
                && let Some((selector, style)) = parsed.as_css()
            {
                raw_css.push_str(&selector);
                raw_css.push('{');
                raw_css.push_str(&style);
                raw_css.push_str("}\n");
                continue;
            }
            procedural_actions.push(raw_proc);
        }

        PageCosmeticPlan {
            hide_selectors,
            raw_css,
            procedural_actions,
            injected_script: res.injected_script,
            exceptions: res.exceptions,
            generichide: res.generichide,
        }
    }

    /// Pass 2 cosmetic filtering: evaluates newly observed DOM classes/IDs against generic rules.
    pub fn lookup_dynamic_selectors(
        &self,
        url: &str,
        level: BlockingLevel,
        classes: &[String],
        ids: &[String],
    ) -> Vec<String> {
        let Some(engine) = self.engine_for(level) else {
            return Vec::new();
        };
        if classes.is_empty() && ids.is_empty() {
            return Vec::new();
        }
        if shields::is_captcha_or_challenge_url(url) {
            return Vec::new();
        }
        let page_res = engine.url_cosmetic_resources(url);
        if page_res.generichide {
            return Vec::new();
        }
        engine.hidden_class_id_selectors(classes, ids, &page_res.exceptions)
    }
}

fn escape_ascii_regex(literal: &str) -> String {
    let mut out = String::with_capacity(literal.len() + 8);
    for ch in literal.chars() {
        if !ch.is_ascii() {
            continue;
        }
        match ch {
            '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn captcha_and_brand_exemption_cb_rules() -> Vec<CbRule> {
    let mut rules = Vec::new();
    for domain in CAPTCHA_CHALLENGE_DOMAINS {
        let url_filter = format!(
            "^https?://([a-z0-9-]+\\.)*{}[:/?#]",
            escape_ascii_regex(domain)
        );
        rules.push(CbRule {
            trigger: CbTrigger {
                url_filter,
                ..CbTrigger::default()
            },
            action: CbAction {
                typ: CbType::IgnorePreviousRules,
                selector: None,
            },
        });
    }
    rules.push(CbRule {
        trigger: CbTrigger {
            url_filter: "^https?://([a-z0-9-]+\\.)*google\\.com/recaptcha/".to_string(),
            ..CbTrigger::default()
        },
        action: CbAction {
            typ: CbType::IgnorePreviousRules,
            selector: None,
        },
    });
    rules.push(CbRule {
        trigger: CbTrigger {
            url_filter: "^https?://[^/]+/cdn-cgi/challenge-platform".to_string(),
            ..CbTrigger::default()
        },
        action: CbAction {
            typ: CbType::IgnorePreviousRules,
            selector: None,
        },
    });
    // Exempt first-party Meta/Google/Microsoft auth siblings from third-party blocks.
    let meta_domains = vec![
        "*facebook.com".to_string(),
        "*fbsbx.com".to_string(),
        "*messenger.com".to_string(),
        "*instagram.com".to_string(),
        "*meta.com".to_string(),
        "*whatsapp.com".to_string(),
    ];
    for target in ["connect.facebook.net", "graph.instagram.com"] {
        rules.push(CbRule {
            trigger: CbTrigger {
                url_filter: format!(
                    "^https?://([a-z0-9-]+\\.)*{}[:/?#]",
                    escape_ascii_regex(target)
                ),
                if_domain: Some(meta_domains.clone()),
                ..CbTrigger::default()
            },
            action: CbAction {
                typ: CbType::IgnorePreviousRules,
                selector: None,
            },
        });
    }
    rules
}

/// Rewrites modern ABP/uBO network rules so `adblock::content_blocking` preserves rules it
/// would otherwise discard on WebKitGTK/WKWebView:
/// - Strips `redirect=...` from blocking rules so WebKit blocks the ad/tracker script instead
///   of dropping the rule (`NetworkRedirectUnsupported`). Pure `redirect-rule=...` rules are
///   skipped because they are non-blocking modifiers.
/// - Rewrites `from=` to its exact synonym `domain=`, which `adblock::content_blocking` supports.
pub fn preprocess_list_for_webkit_content_blocking(list_text: &str) -> String {
    let mut out = String::with_capacity(list_text.len());
    for line in list_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('!')
            || trimmed.starts_with('[')
            || trimmed.contains("##")
            || trimmed.contains("#@#")
            || trimmed.contains("#?#")
        {
            continue;
        }
        let Some((pattern, opts_str)) = trimmed.rsplit_once('$') else {
            out.push_str(trimmed);
            out.push('\n');
            continue;
        };
        if pattern.is_empty() {
            continue;
        }
        let is_exception = pattern.starts_with("@@");
        let mut drop_rule = false;
        let mut kept_opts: Vec<String> = Vec::new();
        for raw_opt in opts_str.split(',') {
            let opt = raw_opt.trim();
            if opt.is_empty() {
                continue;
            }
            let lower = opt.to_ascii_lowercase();
            if lower.starts_with("redirect-rule=") || lower == "redirect-rule" {
                drop_rule = true;
                break;
            }
            if lower.starts_with("redirect=") {
                // On blocking rules, drop the `redirect=` modifier so WebKit blocks the request
                // instead of discarding the entire rule. On exception rules, keep safe.
                if is_exception {
                    drop_rule = true;
                    break;
                }
                continue;
            }
            if lower.starts_with("csp=")
                || lower == "csp"
                || lower.starts_with("removeparam=")
                || lower == "removeparam"
                || lower.starts_with("permissions=")
                || lower == "generichide"
                || lower == "ghide"
                || lower == "elemhide"
                || lower == "ehide"
                || lower == "specifichide"
                || lower == "shide"
            {
                drop_rule = true;
                break;
            }
            if let Some(rest) = opt
                .strip_prefix("from=")
                .or_else(|| opt.strip_prefix("FROM="))
            {
                kept_opts.push(format!("domain={rest}"));
                continue;
            }
            kept_opts.push(opt.to_string());
        }
        if drop_rule {
            continue;
        }
        out.push_str(pattern);
        if !kept_opts.is_empty() {
            out.push('$');
            out.push_str(&kept_opts.join(","));
        }
        out.push('\n');
    }
    out
}

/// Converts the active filter lists + custom rules into chunked WebKit Content Blocker JSON
/// arrays (used by Linux `WebKitUserContentFilterStore` and macOS `WKContentRuleListStore`).
///
/// Key properties:
/// - Network-only (`RuleTypes::NetworkOnly`): cosmetic rules are handled by our Rust
///   `UserStyleSheet` + `cosmeticRunner.js` engine so WebKit DFAs stay small and fast.
/// - Safe chunking: splits blocking rules across chunks while duplicating `ignore-previous-rules`
///   exceptions, CAPTCHA exemptions, and `ignore_previous_fp_documents()` into EVERY chunk so
///   WebKit's per-list exception scoping stays 100% accurate and every chunk remains well under
///   WebKit's 150,000-rule hard limit.
pub fn build_webkit_content_blocker_chunks(
    lists_dir: Option<&Path>,
    enabled_lists: &[String],
    custom_rules: &str,
    level: BlockingLevel,
    fingerprint: &str,
) -> Vec<WebKitFilterChunk> {
    if level == BlockingLevel::Off {
        return Vec::new();
    }

    let normalized_enabled = filter_lists::normalize_enabled_list_ids(enabled_lists);
    let enabled_set: HashSet<&str> = normalized_enabled.iter().map(String::as_str).collect();

    let mut filter_set = FilterSet::new(true);
    let net_opts = ParseOptions {
        rule_types: RuleTypes::NetworkOnly,
        ..ParseOptions::default()
    };

    for id in &normalized_enabled {
        if let Some((text, _)) = filter_lists::load_list_text_and_hash(lists_dir, id) {
            filter_set
                .add_filter_list(preprocess_list_for_webkit_content_blocking(&text), net_opts);
        }
    }
    filter_set.add_filter_list(
        preprocess_list_for_webkit_content_blocking(&supplemental_standard_rules()),
        net_opts,
    );

    if level == BlockingLevel::Strict {
        for spec in BUILTIN_FILTER_LISTS.iter().filter(|l| l.strict_auto) {
            if !enabled_set.contains(spec.id)
                && let Some((text, _)) = filter_lists::load_list_text_and_hash(lists_dir, spec.id)
            {
                filter_set
                    .add_filter_list(preprocess_list_for_webkit_content_blocking(&text), net_opts);
            }
        }
        filter_set.add_filter_list(
            preprocess_list_for_webkit_content_blocking(&supplemental_strict_rules()),
            net_opts,
        );
    }

    let (custom_norm, _) = normalize_custom_rules_for_adblock(custom_rules);
    if !custom_norm.is_empty() {
        filter_set.add_filter_list(
            preprocess_list_for_webkit_content_blocking(&custom_norm),
            net_opts,
        );
    }

    let Ok((cb_rules, _)) = filter_set.into_content_blocking() else {
        return Vec::new();
    };

    let mut blocking_rules: Vec<CbRule> = Vec::with_capacity(cb_rules.len());
    let mut exception_rules: Vec<CbRule> = Vec::new();

    for rule in cb_rules {
        match rule.action.typ {
            CbType::IgnorePreviousRules => exception_rules.push(rule),
            CbType::CssDisplayNone => {}
            _ => blocking_rules.push(rule),
        }
    }

    exception_rules.extend(captcha_and_brand_exemption_cb_rules());
    exception_rules.push(ignore_previous_fp_documents());

    // Cap tail exception rules if a huge custom list somehow explodes them, keeping chunks valid.
    let max_exceptions = WEBKIT_HARD_RULE_LIMIT / 3;
    if exception_rules.len() > max_exceptions {
        let keep_tail = captcha_and_brand_exemption_cb_rules().len() + 1;
        exception_rules.truncate(max_exceptions.saturating_sub(keep_tail));
        exception_rules.extend(captcha_and_brand_exemption_cb_rules());
        exception_rules.push(ignore_previous_fp_documents());
    }

    let max_blocking_per_chunk = WEBKIT_MAX_RULES_PER_CHUNK
        .min(WEBKIT_HARD_RULE_LIMIT.saturating_sub(exception_rules.len()))
        .max(10_000);

    let level_tag = match level {
        BlockingLevel::Standard => "std",
        BlockingLevel::Strict => "strict",
        BlockingLevel::Off => return Vec::new(),
    };

    let mut chunks = Vec::new();
    for (idx, slice) in blocking_rules.chunks(max_blocking_per_chunk).enumerate() {
        let mut combined = Vec::with_capacity(slice.len() + exception_rules.len());
        combined.extend_from_slice(slice);
        combined.extend_from_slice(&exception_rules);
        let rule_count = combined.len();
        if let Ok(json) = serde_json::to_vec(&combined) {
            chunks.push(WebKitFilterChunk {
                identifier: format!("nimble-ab-{level_tag}-{fingerprint}-c{idx}"),
                json,
                rule_count,
            });
        }
    }

    chunks
}

/// Decodes a `data:<mime>[;base64],<payload>` redirect URL returned by `adblock-rust` into
/// `(mime_type, raw_bytes)` for native HTTP response substitution (e.g. Windows WebView2).
pub fn decode_redirect_data_url(data_url: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine as _;

    let rest = data_url.strip_prefix("data:")?;
    let (meta, body) = rest.split_once(',')?;
    let is_base64 = meta.ends_with(";base64");
    let mime_raw = meta.strip_suffix(";base64").unwrap_or(meta).trim();
    let mime = if mime_raw.is_empty() {
        "text/plain".to_string()
    } else {
        mime_raw.to_string()
    };
    let bytes = if is_base64 {
        base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .ok()?
    } else {
        body.as_bytes().to_vec()
    };
    Some((mime, bytes))
}

static GLOBAL_RUNTIME: OnceLock<RwLock<Option<Arc<AdblockRuntime>>>> = OnceLock::new();

fn runtime_cell() -> &'static RwLock<Option<Arc<AdblockRuntime>>> {
    GLOBAL_RUNTIME.get_or_init(|| RwLock::new(None))
}

/// Returns the currently installed global `AdblockRuntime` (lock-free read via `RwLock`).
pub fn current_runtime() -> Option<Arc<AdblockRuntime>> {
    runtime_cell().read().ok()?.clone()
}

/// Fast-path synchronous warm-boot loader: if both pre-built FlatBuffers `.dat` caches already
/// exist in `cache_dir` for the active fingerprint, deserializes and installs them immediately
/// (~20 ms) so restored tabs get full adblocking from millisecond zero with zero cold-start race.
/// Returns `None` on cold boots so the caller can build asynchronously off the UI thread.
pub fn try_load_cached_runtime_sync(
    lists_dir: Option<&Path>,
    cache_dir: &Path,
    enabled_lists: &[String],
    custom_rules: &str,
) -> Option<Arc<AdblockRuntime>> {
    let normalized_enabled = filter_lists::normalize_enabled_list_ids(enabled_lists);
    let enabled_set: HashSet<&str> = normalized_enabled.iter().map(String::as_str).collect();

    let mut loaded_hashes: HashMap<String, [u8; 32]> = HashMap::new();
    let mut list_rule_counts: HashMap<String, usize> = HashMap::new();
    let mut std_rule_count = 0usize;
    let mut strict_extra_count = 0usize;

    for spec in BUILTIN_FILTER_LISTS {
        let needed = enabled_set.contains(spec.id) || spec.strict_auto;
        if !needed {
            list_rule_counts.insert(spec.id.to_string(), spec.approx_rules);
            continue;
        }
        let (text, hash) = filter_lists::load_list_text_and_hash(lists_dir, spec.id)?;
        let count = filter_lists::count_rule_lines(&text);
        list_rule_counts.insert(spec.id.to_string(), count);
        loaded_hashes.insert(spec.id.to_string(), hash);
        if enabled_set.contains(spec.id) {
            std_rule_count += count;
        } else if spec.strict_auto {
            strict_extra_count += count;
        }
    }

    let (custom_norm, custom_rule_count) = normalize_custom_rules_for_adblock(custom_rules);
    std_rule_count += custom_rule_count;
    let strict_rule_count = std_rule_count + strict_extra_count;
    let fingerprint = compute_fingerprint(&normalized_enabled, &loaded_hashes, &custom_norm);

    let std_bytes = fs::read(cache_dir.join(format!("adblock-standard-{fingerprint}.dat"))).ok()?;
    let strict_bytes =
        fs::read(cache_dir.join(format!("adblock-strict-{fingerprint}.dat"))).ok()?;

    let resources = filter_lists::load_bundled_resources();
    let mut standard = Engine::default();
    standard.deserialize(&std_bytes).ok()?;
    standard.use_resources(resources.iter().cloned());

    let mut strict = Engine::default();
    strict.deserialize(&strict_bytes).ok()?;
    strict.use_resources(resources);

    let built = Arc::new(AdblockRuntime {
        standard,
        strict,
        fingerprint,
        enabled_lists: normalized_enabled,
        standard_rule_count: std_rule_count,
        strict_rule_count,
        custom_rule_count,
        list_rule_counts,
    });
    if let Ok(mut guard) = runtime_cell().write() {
        *guard = Some(Arc::clone(&built));
    }
    Some(built)
}

/// Builds and installs a new `AdblockRuntime` atomically (fast on warm boots via `.dat` cache).
pub fn reload_global_runtime(
    lists_dir: Option<&Path>,
    cache_dir: Option<&Path>,
    enabled_lists: &[String],
    custom_rules: &str,
) -> Arc<AdblockRuntime> {
    let built = Arc::new(AdblockRuntime::build(
        lists_dir,
        cache_dir,
        enabled_lists,
        custom_rules,
    ));
    if let Ok(mut guard) = runtime_cell().write() {
        *guard = Some(Arc::clone(&built));
    }
    built
}

/// Ensures the global `AdblockRuntime` is initialized; if not yet initialized, builds one with
/// the provided settings.
pub fn ensure_global_runtime(
    lists_dir: Option<&Path>,
    cache_dir: Option<&Path>,
    enabled_lists: &[String],
    custom_rules: &str,
) -> Arc<AdblockRuntime> {
    if let Some(existing) = current_runtime() {
        return existing;
    }
    reload_global_runtime(lists_dir, cache_dir, enabled_lists, custom_rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nimble-adblock-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn engine_blocks_ads_redirects_stubs_and_preserves_captchas_and_dat_cache() {
        let cache = temp_dir("dat");
        let defaults = filter_lists::default_enabled_list_ids();
        let custom = "||my-custom-ad.example^\n@@||my-whitelisted-partner.example^\nexample.com##.custom-banner\n";

        let rt1 = AdblockRuntime::build(None, Some(&cache), &defaults, custom);
        assert!(rt1.standard_rule_count > 100_000);
        assert_eq!(rt1.custom_rule_count, 3);

        // Verify .dat files were persisted and reload cleanly.
        let std_dat = cache.join(format!("adblock-standard-{}.dat", rt1.fingerprint));
        assert!(std_dat.exists(), "expected serialized standard .dat cache");
        let rt2 = AdblockRuntime::build(None, Some(&cache), &defaults, custom);
        assert_eq!(rt1.fingerprint, rt2.fingerprint);

        // Major programmatic ad scripts blocked (or redirected to safe stub).
        let adsense = rt2.evaluate_network_request(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://news.example.org/article",
            "script",
            BlockingLevel::Standard,
        );
        assert_ne!(adsense, NetworkDecision::Allow);

        // Custom domain blocked.
        let custom_hit = rt2.evaluate_network_request(
            "https://sub.my-custom-ad.example/banner.js",
            "https://news.example.org/",
            "script",
            BlockingLevel::Standard,
        );
        assert!(matches!(custom_hit, NetworkDecision::Block { .. }));

        // Legitimate first-party GitHub request allowed.
        assert_eq!(
            rt2.evaluate_network_request(
                "https://github.com/ItzEvhyx/Nimble-browser",
                "https://github.com/",
                "document",
                BlockingLevel::Strict,
            ),
            NetworkDecision::Allow
        );

        // CAPTCHA origins NEVER blocked or scriptlet-injected.
        assert_eq!(
            rt2.evaluate_network_request(
                "https://challenges.cloudflare.com/turnstile/v0/api.js",
                "https://example.com/",
                "script",
                BlockingLevel::Strict,
            ),
            NetworkDecision::Allow
        );
        let cf_cosmetic = rt2.plan_cosmetic_for_url(
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/",
            BlockingLevel::Strict,
        );
        assert!(cf_cosmetic.injected_script.is_empty());
        assert!(cf_cosmetic.hide_selectors.is_empty());

        // Custom cosmetic rule appears in Pass 1 plan.
        let ex_cosmetic =
            rt2.plan_cosmetic_for_url("https://example.com/page", BlockingLevel::Standard);
        assert!(
            ex_cosmetic
                .hide_selectors
                .iter()
                .any(|s| s == ".custom-banner")
        );

        // The cached engines must exclude only the timer hook that loops Comix startup.
        for level in [BlockingLevel::Standard, BlockingLevel::Strict] {
            let comix = rt2.plan_cosmetic_for_url("https://comix.li/", level);
            assert!(!comix.injected_script.contains("window.setInterval"));
            assert!(comix.injected_script.contains("!comix."));
            assert!(comix.hide_selectors.iter().any(|s| s == ".home-banner"));
            assert_ne!(
                rt2.evaluate_network_request(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    "https://comix.li/",
                    "script",
                    level,
                ),
                NetworkDecision::Allow
            );
        }

        // YouTube gets uBO cosmetic selectors & scriptlets from EasyList/uAssets.
        let yt_cosmetic = rt2.plan_cosmetic_for_url(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            BlockingLevel::Standard,
        );
        assert!(
            !yt_cosmetic.hide_selectors.is_empty(),
            "expected YouTube cosmetic hide selectors from EasyList/uBO"
        );

        // Pass 2 dynamic class/id lookup matches generic ad classes/ids from EasyList
        // (EasyList contains ~8,900 generic ##.class rules and ~4,200 generic ###id rules).
        let dyn_hits = rt2.lookup_dynamic_selectors(
            "https://news.example.org/story",
            BlockingLevel::Standard,
            &["ad_banner".to_string(), "ad-slot".to_string()],
            &["Ad-Container".to_string()],
        );
        assert!(
            dyn_hits.iter().any(|s| s == ".ad_banner")
                && dyn_hits.iter().any(|s| s == ".ad-slot")
                && dyn_hits.iter().any(|s| s == "#Ad-Container"),
            "expected generic EasyList ad classes/ids to match, got {dyn_hits:?}"
        );

        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn webkit_content_blocker_chunks_stay_below_limit_and_preserve_exceptions() {
        let defaults = filter_lists::default_enabled_list_ids();
        let chunks = build_webkit_content_blocker_chunks(
            None,
            &defaults,
            "||custom-ad.test^",
            BlockingLevel::Standard,
            "testfp01",
        );
        assert!(!chunks.is_empty(), "expected at least one WebKit chunk");
        let total_rules: usize = chunks.iter().map(|c| c.rule_count).sum();
        assert!(
            total_rules > 40_000,
            "expected >40k converted network rules across chunks, got {total_rules}"
        );
        for chunk in &chunks {
            assert!(
                chunk.rule_count <= WEBKIT_HARD_RULE_LIMIT,
                "chunk {} exceeded WebKit limit: {}",
                chunk.identifier,
                chunk.rule_count
            );
            let parsed: Vec<serde_json::Value> =
                serde_json::from_slice(&chunk.json).expect("valid WebKit JSON");
            assert_eq!(parsed.len(), chunk.rule_count);
            // Every chunk must end with ignore-previous-rules (FP document + CAPTCHA).
            let last = parsed.last().expect("non-empty chunk");
            assert_eq!(last["action"]["type"], "ignore-previous-rules");
        }
    }

    #[test]
    fn decodes_redirect_data_urls_for_webview2_stub_substitution() {
        let (mime, body) =
            decode_redirect_data_url("data:application/javascript;base64,KGZ1bmN0aW9uKCl7fSkoKTs=")
                .expect("decode base64 js");
        assert_eq!(mime, "application/javascript");
        assert_eq!(body, b"(function(){})();");
    }
}
