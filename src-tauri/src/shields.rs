use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

const SHIELDS_VERSION: u32 = 2;
const MAX_CUSTOM_RULES: usize = 2000;
const MAX_BLOCKED_DOMAINS_PER_TAB: usize = 32;

// Bump version suffixes whenever bundled rules change so cached WebKit DFAs recompile cleanly.
pub const FILTER_ID_STANDARD: &str = "nimble-shields-standard-v4";
pub const FILTER_ID_STRICT: &str = "nimble-shields-strict-v2";
pub const FILTER_ID_HTTPS: &str = "nimble-shields-https-v1";
pub const FILTER_ID_SCRIPTS: &str = "nimble-shields-scripts-v1";
pub const FILTER_ID_3P_COOKIES: &str = "nimble-shields-3p-cookies-v2";
pub const FILTER_ID_CUSTOM: &str = "nimble-shields-custom-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum BlockingLevel {
    Off,
    #[default]
    Standard,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteShieldsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub level: BlockingLevel,
    #[serde(default)]
    pub https_upgrade: bool,
    #[serde(default)]
    pub block_scripts: bool,
    #[serde(default)]
    pub block_third_party_cookies: bool,
}

fn default_true() -> bool {
    true
}

impl Default for SiteShieldsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            level: BlockingLevel::Standard,
            https_upgrade: false,
            block_scripts: false,
            block_third_party_cookies: false,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteShieldsPatch {
    pub enabled: Option<bool>,
    pub level: Option<BlockingLevel>,
    pub https_upgrade: Option<bool>,
    pub block_scripts: Option<bool>,
    pub block_third_party_cookies: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldsStore {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub defaults: SiteShieldsConfig,
    #[serde(default)]
    pub sites: HashMap<String, SiteShieldsConfig>,
    #[serde(default)]
    pub custom_rules: String,
    #[serde(default)]
    pub total_blocked: u64,
    #[serde(default = "crate::filter_lists::default_enabled_list_ids")]
    pub enabled_lists: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_update_lists: bool,
    #[serde(default)]
    pub last_lists_update_ms: Option<u64>,
}

fn default_version() -> u32 {
    SHIELDS_VERSION
}

impl Default for ShieldsStore {
    fn default() -> Self {
        Self {
            version: SHIELDS_VERSION,
            defaults: SiteShieldsConfig::default(),
            sites: HashMap::new(),
            custom_rules: String::new(),
            total_blocked: 0,
            enabled_lists: crate::filter_lists::default_enabled_list_ids(),
            auto_update_lists: true,
            last_lists_update_ms: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TabShieldsStats {
    pub blocked_count: u32,
    pub blocked_domains: Vec<String>,
}

impl TabShieldsStats {
    pub fn record(&mut self, domain: &str) {
        self.blocked_count = self.blocked_count.saturating_add(1);
        let clean = normalize_host(domain);
        if !clean.is_empty()
            && self.blocked_domains.len() < MAX_BLOCKED_DOMAINS_PER_TAB
            && !self.blocked_domains.iter().any(|d| d == &clean)
        {
            self.blocked_domains.push(clean);
        }
    }

    pub fn reset(&mut self) {
        self.blocked_count = 0;
        self.blocked_domains.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldsSnapshot {
    pub host: Option<String>,
    pub effective: SiteShieldsConfig,
    pub defaults: SiteShieldsConfig,
    pub has_site_override: bool,
    pub blocked_count: u32,
    pub blocked_domains: Vec<String>,
    pub total_blocked: u64,
    pub custom_rules: String,
    pub custom_rule_count: usize,
    pub filter_lists: Vec<crate::filter_lists::FilterListEntry>,
    pub active_rule_count: usize,
    pub auto_update_lists: bool,
    pub last_lists_update_ms: Option<u64>,
}

pub fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let no_dot = trimmed.trim_end_matches('.');
    no_dot.strip_prefix("www.").unwrap_or(no_dot).to_string()
}

pub fn host_from_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    let norm = normalize_host(host);
    (!norm.is_empty()).then_some(norm)
}

pub const TEXT_SELECTION_HIGHLIGHT_CSS: &str =
    "::selection { background-color: #2563EB !important; color: #ffffff !important; }\n";

/// Lightweight DocumentStart style injector for Windows WebView2 and macOS WKWebView so
/// highlighted text on web pages uses Nimble's crisp `#2563EB` selection highlight.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const TEXT_SELECTION_HIGHLIGHT_JS: &str = r#"(function(){
  const host = (location.hostname || '').toLowerCase();
  if (/(?:^|\.)(?:challenges\.cloudflare\.com|recaptcha\.net|hcaptcha\.com|arkoselabs\.com|funcaptcha\.com|captcha-delivery\.com|datadome\.co|awswaf\.com|geetest\.com|mtcaptcha\.com|friendlycaptcha\.(?:com|eu))$/.test(host)) return;
  function inject() {
    if (document.getElementById('__nimble-selection-style')) return;
    const root = document.head || document.documentElement;
    if (!root) return;
    const el = document.createElement('style');
    el.id = '__nimble-selection-style';
    el.textContent = '::selection { background-color: #2563EB !important; color: #ffffff !important; }';
    root.appendChild(el);
  }
  inject();
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', inject, { once: true });
  }
})();"#;

impl ShieldsStore {
    pub fn load_from_path_with_migrated(path: &Path) -> (Self, bool) {
        let Ok(raw) = fs::read_to_string(path) else {
            return (Self::default(), false);
        };
        let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
            return (Self::default(), false);
        };
        let prev_version = store.version;
        let migrated = prev_version < SHIELDS_VERSION;
        store.version = SHIELDS_VERSION;
        let normalized_sites = store
            .sites
            .into_iter()
            .filter_map(|(k, v)| {
                let norm = normalize_host(&k);
                (!norm.is_empty()).then_some((norm, v))
            })
            .collect();
        store.sites = normalized_sites;
        if prev_version < 2
            && !store
                .enabled_lists
                .iter()
                .any(|id| id == crate::filter_lists::LIST_ID_OISD_SMALL)
        {
            store
                .enabled_lists
                .push(crate::filter_lists::LIST_ID_OISD_SMALL.to_string());
        }
        store.enabled_lists = crate::filter_lists::normalize_enabled_list_ids(&store.enabled_lists);
        (store, migrated)
    }

    pub fn load_from_path(path: &Path) -> Self {
        Self::load_from_path_with_migrated(path).0
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let payload = serde_json::to_vec_pretty(self)
            .map_err(|err| format!("failed to serialize shields config: {err}"))?;
        crate::platform::paths::write_private_file_atomic(path, &payload)
            .map_err(|err| format!("failed to commit shields config: {err}"))?;
        Ok(())
    }

    pub fn effective_for_host(&self, host: Option<&str>) -> SiteShieldsConfig {
        let Some(host) = host.map(normalize_host).filter(|h| !h.is_empty()) else {
            return self.defaults.clone();
        };
        self.sites
            .get(&host)
            .cloned()
            .unwrap_or_else(|| self.defaults.clone())
    }

    pub fn update_site(&mut self, host: &str, patch: SiteShieldsPatch) -> SiteShieldsConfig {
        let key = normalize_host(host);
        if key.is_empty() {
            return self.defaults.clone();
        }
        let mut cfg = self
            .sites
            .get(&key)
            .cloned()
            .unwrap_or_else(|| self.defaults.clone());
        apply_patch(&mut cfg, patch);
        if cfg == self.defaults {
            self.sites.remove(&key);
        } else {
            self.sites.insert(key, cfg.clone());
        }
        cfg
    }

    pub fn update_defaults(&mut self, patch: SiteShieldsPatch) -> SiteShieldsConfig {
        apply_patch(&mut self.defaults, patch);
        self.defaults.clone()
    }

    pub fn set_custom_rules(&mut self, raw: String) -> usize {
        self.custom_rules = raw;
        crate::adblock_engine::normalize_custom_rules_for_adblock(&self.custom_rules).1
    }

    pub fn toggle_filter_list(&mut self, list_id: &str, enabled: bool) -> bool {
        if !crate::filter_lists::is_known_list_id(list_id) {
            return false;
        }
        let mut next: Vec<String> = self
            .enabled_lists
            .iter()
            .filter(|id| id.as_str() != list_id)
            .cloned()
            .collect();
        if enabled {
            next.push(list_id.to_string());
        }
        let normalized = crate::filter_lists::normalize_enabled_list_ids(&next);
        if normalized == self.enabled_lists {
            return false;
        }
        self.enabled_lists = normalized;
        true
    }

    pub fn set_auto_update_lists(&mut self, enabled: bool) {
        self.auto_update_lists = enabled;
    }

    pub fn record_lists_updated(&mut self, updated_at_ms: u64) {
        self.last_lists_update_ms = Some(updated_at_ms);
    }

    pub fn snapshot_for(
        &self,
        host: Option<&str>,
        tab_stats: Option<&TabShieldsStats>,
    ) -> ShieldsSnapshot {
        let normalized_host = host.map(normalize_host).filter(|h| !h.is_empty());
        let has_site_override = normalized_host
            .as_deref()
            .is_some_and(|h| self.sites.contains_key(h));
        let effective = self.effective_for_host(normalized_host.as_deref());
        let custom_rule_count =
            crate::adblock_engine::normalize_custom_rules_for_adblock(&self.custom_rules).1;
        let runtime = crate::adblock_engine::current_runtime();
        let filter_lists = crate::filter_lists::catalog_entries(
            &self.enabled_lists,
            runtime.as_ref().map(|r| &r.list_rule_counts),
        );
        let active_rule_count = runtime.as_ref().map_or_else(
            || {
                filter_lists
                    .iter()
                    .filter(|l| {
                        l.enabled || (effective.level == BlockingLevel::Strict && l.strict_auto)
                    })
                    .map(|l| l.rule_count)
                    .sum::<usize>()
                    + custom_rule_count
            },
            |r| match effective.level {
                BlockingLevel::Strict => r.strict_rule_count,
                BlockingLevel::Standard => r.standard_rule_count,
                BlockingLevel::Off => 0,
            },
        );
        ShieldsSnapshot {
            host: normalized_host,
            effective,
            defaults: self.defaults.clone(),
            has_site_override,
            blocked_count: tab_stats.map_or(0, |s| s.blocked_count),
            blocked_domains: tab_stats.map_or_else(Vec::new, |s| s.blocked_domains.clone()),
            total_blocked: self.total_blocked,
            custom_rules: self.custom_rules.clone(),
            custom_rule_count,
            filter_lists,
            active_rule_count,
            auto_update_lists: self.auto_update_lists,
            last_lists_update_ms: self.last_lists_update_ms,
        }
    }
}

fn apply_patch(cfg: &mut SiteShieldsConfig, patch: SiteShieldsPatch) {
    if let Some(enabled) = patch.enabled {
        cfg.enabled = enabled;
    }
    if let Some(level) = patch.level {
        cfg.level = level;
    }
    if let Some(https_upgrade) = patch.https_upgrade {
        cfg.https_upgrade = https_upgrade;
    }
    if let Some(block_scripts) = patch.block_scripts {
        cfg.block_scripts = block_scripts;
    }
    if let Some(block_3p) = patch.block_third_party_cookies {
        cfg.block_third_party_cookies = block_3p;
    }
}

/// Curated Standard ad, tracker, analytics, telemetry, YouTube ad, and Pinterest ad domains.
pub const STANDARD_BLOCKED_DOMAINS: &[&str] = &[
    // Google Ads / DoubleClick / Analytics / Tag Manager
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "tpc.googlesyndication.com",
    "fundingchoicesmessages.google.com",
    "imasdk.googleapis.com",
    "analytics.google.com",
    "stats.g.doubleclick.net",
    // Meta / Facebook / Instagram Ads & Pixels
    "connect.facebook.net",
    "an.facebook.com",
    "pixel.facebook.com",
    "graph.instagram.com",
    // Amazon Ads & Measurement
    "amazon-adsystem.com",
    "aax.amazon-adsystem.com",
    "fls-na.amazon.com",
    "fls-eu.amazon.com",
    // Pinterest Ads & Tracking Beacons
    "ct.pinterest.com",
    "trk.pinterest.com",
    "trk2.pinterest.com",
    "log.pinterest.com",
    "widgets.pinterest.com",
    // YouTube / Google Video Ads
    "s0.2mdn.net",
    "2mdn.net",
    "static.doubleclick.net",
    "ad.doubleclick.net",
    "pubads.g.doubleclick.net",
    "securepubads.g.doubleclick.net",
    // Major Programmatic Ad Exchanges & Networks
    "adnxs.com",
    "adsrvr.org",
    "advertising.com",
    "adform.net",
    "adroll.com",
    "adcolony.com",
    "admob.com",
    "adsafeprotected.com",
    "adsystem.com",
    "adtechus.com",
    "bidswitch.net",
    "bluekai.com",
    "casalemedia.com",
    "contextweb.com",
    "criteo.com",
    "criteo.net",
    "demdex.net",
    "doubleverify.com",
    "exelator.com",
    "exoclick.com",
    "eyeota.net",
    "flashtalking.com",
    "gumgum.com",
    "id5-sync.com",
    "indexww.com",
    "innovid.com",
    "integralads.com",
    "ipredictive.com",
    "krxd.net",
    "lijit.com",
    "liadm.com",
    "liveintent.com",
    "lotame.com",
    "mathtag.com",
    "media.net",
    "mediavine.com",
    "mgid.com",
    "moatads.com",
    "mookie1.com",
    "narrativ.com",
    "nexac.com",
    "openx.net",
    "outbrain.com",
    "outbrainimg.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    // Streaming, Popunder, Push-Ad & Affiliate Redirect Networks (Adcash, Monetag, Adsterra, HilltopAds, Clickadu, etc.)
    "acscdn.com",
    "usrpubtrck.com",
    "adcash.com",
    "adcash.net",
    "ufpcdn.com",
    "youradexchange.com",
    "onclickalgo.com",
    "onclickmax.com",
    "onclickperformance.com",
    "onclicksuper.com",
    "dolohen.com",
    "monetag.com",
    "alwingulla.com",
    "tzegilo.com",
    "glizauvo.net",
    "propu.sh",
    "pushame.com",
    "wpushsdk.com",
    "in-page-push.com",
    "notifpush.com",
    "adsterra.com",
    "highperformanceformat.com",
    "effectivegatecpm.com",
    "profitablegatecpm.com",
    "topcreativeformat.com",
    "hilltopads.net",
    "hilltopads.com",
    "clickadu.com",
    "clickadilla.com",
    "galaksion.com",
    "juicyads.com",
    "trafficjunky.net",
    "trafficstars.com",
    "tsyndicate.com",
    "magsrv.com",
    "realsrv.com",
    "pemsrv.com",
    "exosrv.com",
    "adxadserv.com",
    "doublepimp.com",
    "bidgear.com",
    "dtscout.com",
    "betteradsystem.com",
    "a-ads.com",
    "popunderjs.com",
    "popmyads.com",
    "adspyglass.com",
    "admaven.com",
    "whos.amung.us",
    "histats.com",
    "statcounter.com",
    "pubmatic.com",
    "quantcount.com",
    "quantserve.com",
    "revcontent.com",
    "rfihub.com",
    "richaudience.com",
    "rlcdn.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "sharethrough.com",
    "simpli.fi",
    "sitescout.com",
    "smartadserver.com",
    "sonobi.com",
    "spotxchange.com",
    "stickyadstv.com",
    "taboola.com",
    "taboolasyndication.com",
    "tapad.com",
    "teads.tv",
    "tremorhub.com",
    "tribalfusion.com",
    "triplelift.com",
    "turn.com",
    "undertone.com",
    "unrulymedia.com",
    "yieldmo.com",
    "zemanta.com",
    "33across.com",
    "3lift.com",
    // Social / Platform Ad Trackers
    "ads-twitter.com",
    "static.ads-twitter.com",
    "analytics.twitter.com",
    "ads.linkedin.com",
    "px.ads.linkedin.com",
    "snap.licdn.com",
    "analytics.tiktok.com",
    "ads.tiktok.com",
    "business-api.tiktok.com",
    "sc-static.net",
    "tr.snapchat.com",
    "events.reddit.com",
    "events.redditmedia.com",
    "alb.reddit.com",
    "ads.yahoo.com",
    "analytics.yahoo.com",
    "bat.bing.com",
    "clarity.ms",
    "c.bing.com",
    "browser.events.data.microsoft.com",
    // Analytics, Session Replay & Telemetry
    "hotjar.com",
    "hotjar.io",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "luckyorange.com",
    "smartlook.com",
    "logrocket.com",
    "mixpanel.com",
    "api-js.mixpanel.com",
    "segment.io",
    "segment.com",
    "api.segment.io",
    "cdn.segment.com",
    "amplitude.com",
    "api.amplitude.com",
    "api2.amplitude.com",
    "heapanalytics.com",
    "kissmetrics.com",
    "chartbeat.com",
    "chartbeat.net",
    "parsely.com",
    "omtrdc.net",
    "2o7.net",
    "newrelic.com",
    "nr-data.net",
    "bam.nr-data.net",
    "js-agent.newrelic.com",
    "browser-intake-datadoghq.com",
    "rum.browser-intake-datadoghq.com",
    "sentry.io",
    "bugsnag.com",
    "rollbar.com",
    "branch.io",
    "app.link",
    "appsflyer.com",
    "adjust.com",
    "kochava.com",
    "singular.net",
    "braze.com",
    "onesignal.com",
    "intercom.io",
    "hubspot.com",
    "hs-analytics.net",
    "hsadspixel.net",
    "hs-banner.com",
    "marketo.net",
    "mktoresp.com",
    "pardot.com",
    "drift.com",
    "optimizely.com",
    "vwo.com",
    "abtasty.com",
    "kameleoon.eu",
    "permutive.com",
    "pippio.com",
    "crwdcntrl.net",
    "agkn.com",
    "everesttech.net",
    "serving-sys.com",
    "sizmek.com",
    "fls.doubleclick.net",
    "moatpixel.com",
    "imrworldwide.com",
    "nielsen.com",
    "comscore.com",
    "cedexis.com",
    "mxpnl.com",
    "plausible.io",
    "matomo.cloud",
    "posthog.com",
    "us.i.posthog.com",
    "eu.i.posthog.com",
    // Carbon / Ethical / Misc Ad Networks
    "srv.carbonads.net",
    "cdn.carbonads.com",
    "buysellads.com",
    "s3.buysellads.com",
    "codefund.io",
    "adzerk.net",
    "e-planning.net",
    "smartclip.net",
    "springserve.com",
    "connatix.com",
    "jwpltx.com",
    "p.typekit.net",
];

/// Additional Strict-mode domains (aggressive third-party trackers, fingerprinters, social widgets).
pub const STRICT_EXTRA_DOMAINS: &[&str] = &[
    "fpjs.io",
    "fingerprintjs.com",
    "cdn.jsdelivr.net/npm/@fingerprintjs",
    "collector.github.com",
    "api.github.com/_private/browser/stats",
    "metrics.icloud.com",
    "px.moatads.com",
    "beacon.krxd.net",
    "pixel.quantserve.com",
    "sb.scorecardresearch.com",
    "pixel.wp.com",
    "stats.wp.com",
    "pixel.rubiconproject.com",
    "sync.outbrain.com",
    "trc.taboola.com",
    "addthis.com",
    "sharethis.com",
    "disqus.com",
    "disquscdn.com",
    "gravatar.com",
    "cdn.cookielaw.org",
    "geolocation.onetrust.com",
    "consent.cookiebot.com",
    "cdn.privacy-mgmt.com",
    "trustarc.com",
    "quantcast.mgr.consensu.org",
    "browser-update.org",
    "static.cloudflareinsights.com",
    "cloudflareinsights.com",
];

/// First-party ad/tracking URL path patterns (YouTube, Pinterest, generic ad endpoints).
const STANDARD_URL_PATTERNS: &[&str] = &[
    "^https?://([a-z0-9-]+\\.)*youtube\\.com/pagead/",
    "^https?://([a-z0-9-]+\\.)*youtube\\.com/ptracking",
    "^https?://([a-z0-9-]+\\.)*youtube\\.com/api/stats/ads",
    "^https?://([a-z0-9-]+\\.)*youtube\\.com/api/stats/qoe\\?.*adformat=",
    "^https?://([a-z0-9-]+\\.)*youtube\\.com/get_midroll_info",
    "^https?://([a-z0-9-]+\\.)*pinterest\\.com/ct\\.html",
    "^https?://([a-z0-9-]+\\.)*pinterest\\.com/v3/offsite/",
    "^https?://([a-z0-9-]+\\.)*pinterest\\.com/resource/Tracking",
    "^https?://[^/]+/ads/adframe",
    "^https?://[^/]+/pagead/",
    "^https?://[^/]+/adserver/",
    "^https?://[^/]+/prebid(\\.min)?\\.js",
    "^https?://[^/]+/gpt\\.js",
    "^https?://[^/]+/script/aclib\\.js",
    "^https?://[^/]+/script/suv[0-9]+\\.js",
    "^https?://[^/]+/popunder(\\.min)?\\.js",
    "^https?://[^/]+/afu\\.php",
    "^https?://[^/]+/ut/hb\\.php",
];

/// Safe cosmetic CSS selectors for native WebKit `css-display-none`.
const STANDARD_COSMETIC_SELECTORS: &[(&str, Option<&str>)] = &[
    (
        "ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-banner-promo-renderer, ytd-statement-banner-renderer, ytd-display-ad-renderer, ytd-promoted-sparkles-web-renderer, ytd-promoted-video-renderer, ytd-compact-promoted-video-renderer, ytd-action-companion-ad-renderer, #masthead-ad, #player-ads, .ytp-ad-overlay-container, .ytp-ad-text-overlay, .ytd-merch-shelf-renderer",
        Some("*youtube.com"),
    ),
    (
        "[data-test-id='pin-promoted'], [data-test-id='promoted-pin'], [data-test-id='ad-pin']",
        Some("*pinterest.com"),
    ),
    (
        "ins.adsbygoogle, [id^='google_ads_iframe_'], [id^='div-gpt-ad-'], .taboola-container, #taboola-below-article-thumbnails, .OUTBRAIN, [data-ad-slot], [data-google-query-id]",
        None,
    ),
];

const STRICT_COSMETIC_SELECTORS: &[(&str, Option<&str>)] = &[(
    ".ad-banner, .ad-container, .ad-wrapper, .ad-slot, .sponsored-post, .sponsored-content, [aria-label='Advertisement'], [aria-label='Sponsored']",
    None,
)];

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

fn domain_url_filter(domain: &str) -> String {
    format!(
        "^https?://([a-z0-9-]+\\.)*{}[:/?#]",
        escape_ascii_regex(domain)
    )
}

/// First-party brand domains exempted from WebKit's native content-blocker rule for dual-use
/// SDK/Graph endpoints (still blocked as third-party trackers across all unrelated sites).
fn first_party_unless_domains(domain: &str) -> Option<&'static [&'static str]> {
    match domain {
        "connect.facebook.net" | "graph.instagram.com" => Some(&[
            "*facebook.com",
            "*fbsbx.com",
            "*messenger.com",
            "*instagram.com",
            "*meta.com",
            "*whatsapp.com",
        ]),
        _ => None,
    }
}

fn build_domain_rules_json(
    domains: &[&str],
    url_patterns: &[&str],
    cosmetic: &[(&str, Option<&str>)],
    third_party_only: bool,
) -> Vec<u8> {
    let mut rules: Vec<serde_json::Value> =
        Vec::with_capacity(domains.len() + url_patterns.len() + cosmetic.len());

    for domain in domains {
        if domain.contains('/') {
            let escaped = escape_ascii_regex(domain);
            let mut trigger = serde_json::json!({
                "url-filter": format!("^https?://([a-z0-9-]+\\.)*{escaped}"),
            });
            if third_party_only {
                trigger["load-type"] = serde_json::json!(["third-party"]);
            }
            if let Some(unless) = first_party_unless_domains(domain) {
                trigger["unless-domain"] = serde_json::json!(unless);
            }
            rules.push(serde_json::json!({
                "trigger": trigger,
                "action": { "type": "block" }
            }));
        } else {
            let mut trigger = serde_json::json!({
                "url-filter": domain_url_filter(domain),
            });
            if third_party_only {
                trigger["load-type"] = serde_json::json!(["third-party"]);
            }
            if let Some(unless) = first_party_unless_domains(domain) {
                trigger["unless-domain"] = serde_json::json!(unless);
            }
            rules.push(serde_json::json!({
                "trigger": trigger,
                "action": { "type": "block" }
            }));
        }
    }

    for pattern in url_patterns {
        rules.push(serde_json::json!({
            "trigger": { "url-filter": pattern },
            "action": { "type": "block" }
        }));
    }

    for (selector, if_domain) in cosmetic {
        let mut trigger = serde_json::json!({ "url-filter": ".*" });
        if let Some(dom) = if_domain {
            trigger["if-domain"] = serde_json::json!([dom]);
        }
        rules.push(serde_json::json!({
            "trigger": trigger,
            "action": {
                "type": "css-display-none",
                "selector": selector
            }
        }));
    }

    serde_json::to_vec(&rules).unwrap_or_else(|_| b"[]".to_vec())
}

pub fn standard_filter_json() -> Vec<u8> {
    build_domain_rules_json(
        STANDARD_BLOCKED_DOMAINS,
        STANDARD_URL_PATTERNS,
        STANDARD_COSMETIC_SELECTORS,
        false,
    )
}

pub fn strict_filter_json() -> Vec<u8> {
    build_domain_rules_json(STRICT_EXTRA_DOMAINS, &[], STRICT_COSMETIC_SELECTORS, true)
}

pub fn https_upgrade_filter_json() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!([
        {
            "trigger": {
                "url-filter": "^http://",
                "unless-domain": ["localhost", "127.0.0.1", "*.localhost", "*.local"]
            },
            "action": {
                "type": "make-https"
            }
        }
    ]))
    .unwrap_or_else(|_| b"[]".to_vec())
}

pub fn block_scripts_filter_json() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!([
        {
            "trigger": {
                "url-filter": ".*",
                "resource-type": ["script"]
            },
            "action": {
                "type": "block"
            }
        }
    ]))
    .unwrap_or_else(|_| b"[]".to_vec())
}

/// Dedicated third-party CAPTCHA / anti-bot challenge domains that must remain exempted
/// from third-party cookie blocking and popunder heuristics so human verification completes
/// and redirects back to the host website instead of looping.
pub const CAPTCHA_CHALLENGE_DOMAINS: &[&str] = &[
    "challenges.cloudflare.com",
    "recaptcha.net",
    "hcaptcha.com",
    "arkoselabs.com",
    "funcaptcha.com",
    "captcha-delivery.com",
    "datadome.co",
    "awswaf.com",
    "geetest.com",
    "mtcaptcha.com",
    "friendlycaptcha.com",
    "friendlycaptcha.eu",
];

pub fn block_3p_cookies_filter_json() -> Vec<u8> {
    let mut rules = vec![serde_json::json!({
        "trigger": {
            "url-filter": ".*",
            "load-type": ["third-party"]
        },
        "action": {
            "type": "block-cookies"
        }
    })];
    for domain in CAPTCHA_CHALLENGE_DOMAINS {
        rules.push(serde_json::json!({
            "trigger": {
                "url-filter": domain_url_filter(domain)
            },
            "action": {
                "type": "ignore-previous-rules"
            }
        }));
    }
    rules.push(serde_json::json!({
        "trigger": {
            "url-filter": "^https?://([a-z0-9-]+\\.)*google\\.com/recaptcha/"
        },
        "action": {
            "type": "ignore-previous-rules"
        }
    }));
    serde_json::to_vec(&rules).unwrap_or_else(|_| b"[]".to_vec())
}

#[derive(Debug, Clone)]
pub struct CompiledCustomRules {
    pub json: Vec<u8>,
    pub rule_count: usize,
    pub blocked_domains: HashSet<String>,
}

fn is_valid_ascii_domain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.contains('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
}

/// Converts user-supplied EasyList / Adblock-Plus rules or plain domain lines into valid
/// WebKit Content Blocker JSON.
pub fn compile_custom_rules_json(raw: &str) -> CompiledCustomRules {
    let mut rules: Vec<serde_json::Value> = Vec::new();
    let mut blocked_domains = HashSet::new();

    for line in raw.lines() {
        if rules.len() >= MAX_CUSTOM_RULES {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('!')
            || trimmed.starts_with('[')
            || (trimmed.starts_with('#') && !trimmed.starts_with("##"))
        {
            continue;
        }

        // Cosmetic hiding: `##selector` or `domain.com##selector`
        if let Some((dom_part, selector)) = trimmed.split_once("##") {
            let sel = selector.trim();
            if sel.is_empty() || !sel.is_ascii() {
                continue;
            }
            let mut trigger = serde_json::json!({ "url-filter": ".*" });
            let dom_clean = normalize_host(dom_part);
            if !dom_clean.is_empty() {
                if !is_valid_ascii_domain(&dom_clean) {
                    continue;
                }
                trigger["if-domain"] = serde_json::json!([format!("*{dom_clean}")]);
            }
            rules.push(serde_json::json!({
                "trigger": trigger,
                "action": {
                    "type": "css-display-none",
                    "selector": sel
                }
            }));
            continue;
        }

        // Exception rule: `@@||domain.com^`
        if let Some(rest) = trimmed.strip_prefix("@@") {
            let body = rest.trim_start_matches("||");
            let domain_part = body
                .split(['^', '/', '$'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_valid_ascii_domain(&domain_part) {
                rules.push(serde_json::json!({
                    "trigger": {
                        "url-filter": ".*",
                        "if-domain": [format!("*{domain_part}")]
                    },
                    "action": { "type": "ignore-previous-rules" }
                }));
            }
            continue;
        }

        // Parse optional `$third-party` / `$script` / `$image` modifiers.
        let (pattern_part, options_part) = match trimmed.split_once('$') {
            Some((p, o)) => (p.trim(), Some(o.trim())),
            None => (trimmed, None),
        };
        let mut third_party = false;
        let mut resource_types: Vec<&'static str> = Vec::new();
        if let Some(opts) = options_part {
            for opt in opts.split(',') {
                match opt.trim().to_ascii_lowercase().as_str() {
                    "third-party" | "3p" => third_party = true,
                    "script" => resource_types.push("script"),
                    "image" => resource_types.push("image"),
                    "stylesheet" => resource_types.push("style-sheet"),
                    "xmlhttprequest" | "xhr" | "fetch" => resource_types.push("raw"),
                    "media" => resource_types.push("media"),
                    "font" => resource_types.push("font"),
                    _ => {}
                }
            }
        }

        // ABP domain syntax `||domain.com^` or `||domain.com/path` or plain `domain.com`
        let stripped = pattern_part.strip_prefix("||").unwrap_or(pattern_part);
        let without_caret = stripped.trim_end_matches('^');
        let lower = without_caret.to_ascii_lowercase();

        let url_filter = if is_valid_ascii_domain(&lower) {
            blocked_domains.insert(normalize_host(&lower));
            domain_url_filter(&lower)
        } else if let Some((host_part, path_part)) = lower.split_once('/')
            && is_valid_ascii_domain(host_part)
            && path_part.is_ascii()
        {
            blocked_domains.insert(normalize_host(host_part));
            format!(
                "^https?://([a-z0-9-]+\\.)*{}/{}",
                escape_ascii_regex(host_part),
                escape_ascii_regex(path_part)
            )
        } else if pattern_part.is_ascii() && pattern_part.len() >= 4 {
            escape_ascii_regex(pattern_part)
        } else {
            continue;
        };

        let mut trigger = serde_json::json!({ "url-filter": url_filter });
        if third_party {
            trigger["load-type"] = serde_json::json!(["third-party"]);
        }
        if !resource_types.is_empty() {
            trigger["resource-type"] = serde_json::json!(resource_types);
        }
        rules.push(serde_json::json!({
            "trigger": trigger,
            "action": { "type": "block" }
        }));
    }

    let rule_count = rules.len();
    let json = serde_json::to_vec(&rules).unwrap_or_else(|_| b"[]".to_vec());
    CompiledCustomRules {
        json,
        rule_count,
        blocked_domains,
    }
}

fn standard_blocked_domain_set() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        STANDARD_BLOCKED_DOMAINS
            .iter()
            .copied()
            .filter(|d| !d.contains('/'))
            .collect()
    })
}

fn strict_blocked_domain_set() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        STRICT_EXTRA_DOMAINS
            .iter()
            .copied()
            .filter(|d| !d.contains('/'))
            .collect()
    })
}

fn lookup_host_in_static_set(host: &str, set: &HashSet<&'static str>) -> Option<&'static str> {
    let mut candidate = host;
    let mut broadest = None;
    loop {
        if let Some(&matched) = set.get(candidate) {
            broadest = Some(matched);
        }
        let Some(dot) = candidate.find('.') else {
            return broadest;
        };
        candidate = &candidate[dot + 1..];
    }
}

fn lookup_host_in_owned_set(host: &str, set: &HashSet<String>) -> Option<String> {
    if set.is_empty() {
        return None;
    }
    let mut candidate = host;
    let mut broadest = None;
    loop {
        if let Some(matched) = set.get(candidate) {
            broadest = Some(matched);
        }
        let Some(dot) = candidate.find('.') else {
            return broadest.cloned();
        };
        candidate = &candidate[dot + 1..];
    }
}

/// Returns `true` when `req_host` and `page_host` belong to the same registrable site or a
/// first-party auth/CDN brand family (e.g. `facebook.com` + `connect.facebook.net` / `fbcdn.net`,
/// `google.com` + `gstatic.com` / `youtube.com`) so third-party tracker rules never break
/// first-party logins such as Facebook QR sign-in or Google OAuth.
pub fn is_same_site_or_brand_sibling(req_host: &str, page_host: &str) -> bool {
    let req_site = registrable_site(req_host);
    let page_site = registrable_site(page_host);
    if req_site.is_empty() || page_site.is_empty() {
        return false;
    }
    if req_site == page_site {
        return true;
    }
    const BRAND_FAMILIES: &[&[&str]] = &[
        &[
            "facebook.com",
            "facebook.net",
            "fbcdn.net",
            "fbsbx.com",
            "messenger.com",
            "instagram.com",
            "meta.com",
            "whatsapp.com",
        ],
        &[
            "google.com",
            "gstatic.com",
            "googleusercontent.com",
            "googleapis.com",
            "ggpht.com",
            "youtube.com",
            "youtu.be",
            "ytimg.com",
        ],
        &[
            "microsoft.com",
            "live.com",
            "microsoftonline.com",
            "office.com",
            "office.net",
            "static.microsoft",
            "cloud.microsoft",
            "skype.com",
            "skypeassets.com",
            "msauth.net",
            "msftauth.net",
            "msn.com",
        ],
        &["zoom.us", "zoom.com", "zoomcdn.com", "zoomgov.com"],
        &["webex.com", "wbx2.com", "cisco.com"],
        &["apple.com", "icloud.com"],
    ];
    BRAND_FAMILIES
        .iter()
        .any(|family| family.contains(&req_site.as_str()) && family.contains(&page_site.as_str()))
}

fn is_fast_skip_media_cdn_host(host: &str) -> bool {
    const SAFE_CDNS: &[&str] = &[
        "googlevideo.com",
        "ytimg.com",
        "ggpht.com",
        "fbcdn.net",
        "fbsbx.com",
        "gstatic.com",
        "githubassets.com",
        "githubusercontent.com",
    ];
    SAFE_CDNS.iter().any(|suffix| {
        host == *suffix
            || (host.len() > suffix.len()
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.')
    })
}

/// Fast O(depth) Rust-side domain & path check matching our bundled rules, respecting third-party
/// scope when `page_host` is provided (so first-party and brand-sibling auth/SDK requests such as
/// `connect.facebook.net` on `facebook.com` are never blocked).
pub fn matched_blocked_domain_for_page(
    resource_url: &str,
    page_host: Option<&str>,
    level: BlockingLevel,
    custom_domains: &HashSet<String>,
) -> Option<String> {
    if level == BlockingLevel::Off {
        return None;
    }
    if !resource_url.starts_with("https://") && !resource_url.starts_with("http://") {
        return None;
    }
    if is_captcha_or_challenge_url(resource_url) {
        return None;
    }

    // Prefer the full Brave `adblock-rust` runtime when initialized (covers ~160k-220k rules,
    // full ABP/uBO syntax, exceptions, and custom rules).
    if let Some(runtime) = crate::adblock_engine::current_runtime() {
        let source_url = page_host
            .map(|h| format!("https://{h}/"))
            .unwrap_or_else(|| "https://nimble.invalid/".to_string());
        match runtime.evaluate_network_request(resource_url, &source_url, "other", level) {
            crate::adblock_engine::NetworkDecision::Block { matched_domain }
            | crate::adblock_engine::NetworkDecision::Redirect { matched_domain, .. } => {
                return Some(matched_domain);
            }
            crate::adblock_engine::NetworkDecision::Allow => {}
        }
    }

    let parsed = Url::parse(resource_url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();

    if custom_domains.is_empty() && is_fast_skip_media_cdn_host(&host) {
        return None;
    }

    let is_first_party = page_host.is_some_and(|p| is_same_site_or_brand_sibling(&host, p));

    if !is_first_party {
        if let Some(domain) = lookup_host_in_static_set(&host, standard_blocked_domain_set()) {
            return Some(domain.to_string());
        }
        if level == BlockingLevel::Strict
            && let Some(domain) = lookup_host_in_static_set(&host, strict_blocked_domain_set())
        {
            return Some(domain.to_string());
        }
    }
    if let Some(domain) = lookup_host_in_owned_set(&host, custom_domains) {
        return Some(domain);
    }

    // Check first-party YouTube / Pinterest ad paths and generic ad endpoints.
    let path = parsed.path();
    if (host.ends_with("youtube.com")
        && (path.starts_with("/pagead/")
            || path.starts_with("/ptracking")
            || path.starts_with("/api/stats/ads")
            || path.starts_with("/get_midroll_info")))
        || (host.ends_with("pinterest.com")
            && (path.starts_with("/ct.html")
                || path.starts_with("/v3/offsite/")
                || path.starts_with("/resource/Tracking")))
        || path.starts_with("/pagead/")
        || path.starts_with("/adserver/")
        || path.starts_with("/ads/adframe")
        || path.starts_with("/prebid.js")
        || path.starts_with("/prebid.min.js")
        || path.starts_with("/gpt.js")
        || path.starts_with("/script/aclib.js")
        || (path.starts_with("/script/suv") && path.ends_with(".js"))
        || path.starts_with("/popunder.js")
        || path.starts_with("/popunder.min.js")
        || path.starts_with("/afu.php")
        || path.starts_with("/ut/hb.php")
    {
        return Some(normalize_host(&host));
    }
    None
}

/// Fast Rust-side domain check matching our bundled rules (used to accurately attribute
/// blocked subresources to Shields when WebKit cancels a content-blocked load).
pub fn matched_blocked_domain(
    resource_url: &str,
    level: BlockingLevel,
    custom_domains: &HashSet<String>,
) -> Option<String> {
    matched_blocked_domain_for_page(resource_url, None, level, custom_domains)
}

/// Extracts a best-effort registrable site (eTLD+1) for same-site comparisons.
pub fn registrable_site(host: &str) -> String {
    let norm = normalize_host(host);
    let parts: Vec<&str> = norm.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return norm;
    }
    let last = parts[parts.len() - 1];
    let second_last = parts[parts.len() - 2];
    let is_compound_cc = last.len() == 2
        && matches!(
            second_last,
            "co" | "com" | "net" | "org" | "gov" | "edu" | "ac" | "ne" | "or"
        );
    if is_compound_cc && parts.len() >= 3 {
        format!("{}.{}.{}", parts[parts.len() - 3], second_last, last)
    } else {
        format!("{second_last}.{last}")
    }
}

fn is_same_site(a: Option<&str>, b: &str) -> bool {
    let Some(opener_host) = a.and_then(host_from_url) else {
        return false;
    };
    let Some(target_host) = host_from_url(b) else {
        return false;
    };
    registrable_site(&opener_host) == registrable_site(&target_host)
}

/// Returns `true` for CAPTCHA and anti-bot verification origins/paths (Cloudflare Turnstile
/// & Managed Challenge, Google reCAPTCHA, hCaptcha, Arkose/FunCaptcha, DataDome, AWS WAF,
/// GeeTest, MTCaptcha, Friendly Captcha) that must never be blocked, tampered with, or allowed
/// to clobber a parent tab's User-Agent / Shields configuration.
pub fn is_captcha_or_challenge_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let host = normalize_host(parsed.host_str().unwrap_or(""));
    if host.is_empty() {
        return false;
    }
    let path = parsed.path().to_ascii_lowercase();
    if path.starts_with("/cdn-cgi/challenge-platform") {
        return true;
    }
    if (host == "google.com" || host.ends_with(".google.com")) && path.starts_with("/recaptcha") {
        return true;
    }
    CAPTCHA_CHALLENGE_DOMAINS.iter().any(|domain| {
        host == *domain
            || (host.len() > domain.len()
                && host.ends_with(domain)
                && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
    })
}

/// Returns true for trusted OAuth/SSO/payment/captcha flows that legitimately spawn popups.
pub fn is_oauth_or_identity_url(raw_url: &str) -> bool {
    if is_captcha_or_challenge_url(raw_url) {
        return true;
    }
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let host = normalize_host(parsed.host_str().unwrap_or(""));
    let path = parsed.path().to_ascii_lowercase();
    let query = parsed.query().unwrap_or("").to_ascii_lowercase();

    let trusted_identity_host = matches!(
        host.as_str(),
        "accounts.google.com"
            | "appleid.apple.com"
            | "login.microsoftonline.com"
            | "login.live.com"
            | "github.com"
            | "facebook.com"
            | "m.facebook.com"
            | "web.facebook.com"
            | "discord.com"
            | "pinterest.com"
            | "challenges.cloudflare.com"
            | "checkout.stripe.com"
            | "paypal.com"
            | "pay.google.com"
    ) || host.ends_with(".auth0.com")
        || host.ends_with(".okta.com")
        || host.ends_with(".onelogin.com")
        || host.ends_with(".facebook.com");

    if trusted_identity_host {
        return true;
    }

    path.contains("/oauth")
        || path.contains("/authorize")
        || query.contains("response_type=code")
        || query.contains("response_type=token")
        || (query.contains("client_id=") && query.contains("redirect_uri="))
}

fn is_trusted_navigation_opener(opener_url: Option<&str>) -> bool {
    let Some(host) = opener_url.and_then(host_from_url) else {
        return false;
    };
    let site = registrable_site(&host);
    matches!(
        site.as_str(),
        "google.com"
            | "google.com.ph"
            | "google.co.uk"
            | "bing.com"
            | "duckduckgo.com"
            | "yahoo.com"
            | "brave.com"
            | "ecosia.org"
            | "kagi.com"
            | "startpage.com"
            | "github.com"
            | "reddit.com"
            | "facebook.com"
            | "x.com"
            | "twitter.com"
            | "youtube.com"
            | "instagram.com"
            | "tiktok.com"
            | "pinterest.com"
            | "discord.com"
            | "microsoft.com"
            | "live.com"
            | "office.com"
            | "cloud.microsoft"
            | "zoom.us"
            | "webex.com"
            | "jit.si"
            | "8x8.vc"
            | "whereby.com"
            | "gather.town"
    )
}

/// Detects cross-site affiliate redirectors and popunder ad-hop URLs even on rotating domains.
pub fn is_ad_redirect_url(raw_url: &str, opener_url: Option<&str>) -> bool {
    if is_same_site(opener_url, raw_url) || is_oauth_or_identity_url(raw_url) {
        return false;
    }
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let host = normalize_host(parsed.host_str().unwrap_or(""));
    let path = parsed.path().to_ascii_lowercase();
    let query = parsed.query().unwrap_or("").to_ascii_lowercase();

    // Known cross-site affiliate / popunder shorteners and tracking hops.
    if host == "shope.ee"
        || host.starts_with("s.shopee.")
        || host == "invl.io"
        || host == "invol.co"
        || host == "go.skimresources.com"
        || host == "click.linksynergy.com"
        || host == "prf.hn"
        || host == "rstyle.me"
        || host == "clk.omgt5.com"
        || host == "c.lazada.com.ph"
        || host == "s.lazada.com.ph"
        || host.starts_with("go.ad2up")
        || host.starts_with("track.")
        || host.starts_with("clk.")
        || host.starts_with("pop.")
    {
        return true;
    }

    // Popunder / ad-network redirect path & query signatures on cross-site URLs.
    if path.contains("/afu.php")
        || path.contains("/popunder")
        || path.contains("/pop.php")
        || path.contains("/script/aclib")
        || path.contains("/script/suv")
        || path.contains("/ut/hb.php")
    {
        return true;
    }

    query.contains("zoneid=")
        || query.contains("zone_id=")
        || query.contains("clickid=")
        || query.contains("click_id=")
        || query.contains("bannerid=")
        || query.contains("popunder=")
        || query.contains("utm_source=pop")
        || (query.contains("subid=")
            && (path.contains("redirect") || path.contains("click") || path.contains("go")))
}

/// Detects cross-site popunder landing destinations (e.g. e-commerce affiliate spam / gambling
/// popunders like Shopee/Lazada/Temu/1xBet) spawned via script popups from unrelated sites.
fn is_unsolicited_popunder_landing(raw_url: &str, opener_url: Option<&str>) -> bool {
    if is_same_site(opener_url, raw_url) || is_trusted_navigation_opener(opener_url) {
        return false;
    }
    let Some(host) = host_from_url(raw_url) else {
        return false;
    };
    let site = registrable_site(&host);
    site.starts_with("shopee.")
        || site.starts_with("lazada.")
        || site == "temu.com"
        || site.starts_with("aliexpress.")
        || site.starts_with("1xbet.")
        || site.starts_with("melbet.")
        || site.starts_with("mostbet.")
        || site.starts_with("bet365.")
        || site == "stake.com"
        || host.starts_with("s.shopee.")
        || host == "shope.ee"
}

/// Evaluates whether `WebView::create` (new tab / popup request) should be blocked by Shields.
/// Returns `Some(blocked_domain)` if blocked, or `None` if allowed.
pub fn should_block_popup_request(
    target_url: &str,
    opener_url: Option<&str>,
    is_link_click: bool,
    is_user_gesture: bool,
    config: &SiteShieldsConfig,
    custom_domains: &HashSet<String>,
) -> Option<String> {
    if !config.enabled || config.level == BlockingLevel::Off {
        return None;
    }

    let trimmed = target_url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        if !is_user_gesture {
            let domain = opener_url
                .and_then(host_from_url)
                .unwrap_or_else(|| "popup".to_string());
            return Some(domain);
        }
        return None;
    }

    if let Some(domain) = matched_blocked_domain(trimmed, config.level, custom_domains) {
        return Some(domain);
    }

    let target_host = host_from_url(trimmed).unwrap_or_else(|| "popup".to_string());
    if is_ad_redirect_url(trimmed, opener_url) {
        return Some(target_host);
    }

    let same_site = is_same_site(opener_url, trimmed);
    let oauth = is_oauth_or_identity_url(trimmed);

    // Block unsolicited background/timer/unload popups unless same-site or OAuth/SSO.
    if !is_user_gesture && !same_site && !oauth {
        return Some(target_host);
    }

    // Block script-triggered cross-site popunders landing on affiliate/gambling spam targets.
    if !is_link_click && is_unsolicited_popunder_landing(trimmed, opener_url) {
        return Some(target_host);
    }

    // In Strict mode, block all cross-site script-opened popups except OAuth/payment flows.
    if config.level == BlockingLevel::Strict && !is_link_click && !same_site && !oauth {
        return Some(target_host);
    }

    None
}

/// Evaluates follow-up navigations/redirects inside a newly spawned child popup WebView
/// (catches `window.open("about:blank")` -> JS redirect -> ad/Shopee popunder chains).
pub fn should_block_child_popup_navigation(
    target_url: &str,
    opener_url: Option<&str>,
    is_link_click: bool,
    config: &SiteShieldsConfig,
    custom_domains: &HashSet<String>,
) -> Option<String> {
    if !config.enabled || config.level == BlockingLevel::Off {
        return None;
    }
    let trimmed = target_url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return None;
    }
    if let Some(domain) = matched_blocked_domain(trimmed, config.level, custom_domains) {
        return Some(domain);
    }
    let target_host = host_from_url(trimmed).unwrap_or_else(|| "popup".to_string());
    if is_ad_redirect_url(trimmed, opener_url) {
        return Some(target_host);
    }
    if !is_link_click && is_unsolicited_popunder_landing(trimmed, opener_url) {
        return Some(target_host);
    }
    None
}

/// Builds a pure CSS stylesheet string from an `adblock-rust` Pass 1 `PageCosmeticPlan`.
pub fn build_cosmetic_css_from_plan(plan: &crate::adblock_engine::PageCosmeticPlan) -> String {
    let mut css = String::new();
    const CHUNK: usize = 40;
    for chunk in plan.hide_selectors.chunks(CHUNK) {
        if !chunk.is_empty() {
            css.push_str(&chunk.join(","));
            css.push_str("{display:none !important;}\n");
        }
    }
    if !plan.raw_css.is_empty() {
        css.push_str(&plan.raw_css);
        if !css.ends_with('\n') {
            css.push('\n');
        }
    }
    css
}

/// Wraps `cosmeticRunner.js` with the serialized per-URL cosmetic/procedural configuration.
/// When `include_static_css` is `false` (Linux WebKitGTK), static CSS is injected natively via
/// `UserStyleSheet` so `cosmeticRunner.js` handles only procedural filters and Pass 2 dynamic
/// `hidden_class_id_selectors`.
pub fn build_cosmetic_runner_js(
    plan: &crate::adblock_engine::PageCosmeticPlan,
    level: BlockingLevel,
    include_static_css: bool,
) -> String {
    if level == BlockingLevel::Off {
        return String::new();
    }
    let payload = serde_json::json!({
        "hideSelectors": if include_static_css { &plan.hide_selectors[..] } else { &[][..] },
        "rawCss": if include_static_css { plan.raw_css.as_str() } else { "" },
        "proceduralActions": &plan.procedural_actions,
        "generichide": plan.generichide,
        "dynamicGeneric": !plan.generichide,
    });
    let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
    format!(
        "{}({json});",
        include_str!("cosmeticRunner.js")
            .trim_end()
            .trim_end_matches(';')
    )
}

/// Builds the full DocumentStart JS bundle for Windows WebView2 combining:
/// 1. Main-world `adblock-rust` scriptlets (`plan.injected_script`, suppressed on CAPTCHA)
/// 2. Pass 1 static CSS + procedural cosmetic runner + Pass 2 dynamic class/id MutationObserver
/// 3. Existing anti-popunder / click-trap / YouTube & Pinterest fallback script
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub fn build_windows_document_start_js(url: &str, level: BlockingLevel) -> String {
    if level == BlockingLevel::Off {
        return String::new();
    }
    let mut out = String::new();
    if let Some(runtime) = crate::adblock_engine::current_runtime() {
        let plan = runtime.plan_cosmetic_for_url(url, level);
        if !plan.injected_script.is_empty() && !is_captcha_or_challenge_url(url) {
            out.push_str("(function(){try{\n");
            out.push_str(&plan.injected_script);
            out.push_str("\n}catch(_){}})();\n");
        }
        let runner = build_cosmetic_runner_js(&plan, level, true);
        if !runner.is_empty() {
            out.push_str(&runner);
            out.push('\n');
        }
    } else {
        out.push_str(&build_cosmetic_style_js(level));
        out.push('\n');
    }
    out.push_str(COSMETIC_AND_VIDEO_ADBLOCK_JS);
    out
}

/// Builds a lightweight DocumentStart script that injects matching cosmetic `display: none`
/// rules (matching Linux WebKitGTK's native `css-display-none` rules) for non-Linux WebViews.
pub fn build_cosmetic_style_js(level: BlockingLevel) -> String {
    if level == BlockingLevel::Off {
        return String::new();
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    for (selector, if_domain) in STANDARD_COSMETIC_SELECTORS {
        entries.push((
            (*selector).to_string(),
            if_domain.unwrap_or_default().to_string(),
        ));
    }
    if level == BlockingLevel::Strict {
        for (selector, if_domain) in STRICT_COSMETIC_SELECTORS {
            entries.push((
                (*selector).to_string(),
                if_domain.unwrap_or_default().to_string(),
            ));
        }
    }
    let json = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string());
    format!(
        r#"(function(rules){{
  if (window.__nimbleCosmeticCssInstalled) return;
  window.__nimbleCosmeticCssInstalled = true;
  var host = (location.hostname || '').toLowerCase();
  var css = '';
  for (var i = 0; i < rules.length; i++) {{
    var sel = rules[i][0];
    var dom = rules[i][1];
    if (!dom || host === dom || host.endsWith('.' + dom)) {{
      css += sel + '{{display:none !important;}}\n';
    }}
  }}
  if (!css) return;
  function inject() {{
    if (document.getElementById('__nimble-shields-cosmetic')) return;
    var root = document.head || document.documentElement;
    if (!root) return;
    var style = document.createElement('style');
    style.id = '__nimble-shields-cosmetic';
    style.textContent = css;
    root.appendChild(style);
  }}
  inject();
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', inject, {{ once: true }});
  }}
}})({json});"#
    )
}

/// Lightweight DocumentStart scriptlet for anti-popunder/click-hijack defense plus
/// first-party ad pruning on YouTube & Pinterest (used on Windows WebView2). Only injected
/// when Shields are UP, and explicitly skips CAPTCHA/challenge origins and subframes so
/// verification widgets never observe tampered prototypes or synthetic clicks.
pub const COSMETIC_AND_VIDEO_ADBLOCK_JS: &str = concat!(
    r#"(function() {
  const isTopFrame = (function() {
    try { return window === window.top; } catch (_) { return false; }
  })();
  const host = (location.hostname || '').toLowerCase();
  const hrefLower = (location.href || '').toLowerCase();
  const isCaptchaContext =
    /(?:^|\.)(?:challenges\.cloudflare\.com|recaptcha\.net|hcaptcha\.com|arkoselabs\.com|funcaptcha\.com|captcha-delivery\.com|datadome\.co|awswaf\.com|geetest\.com|mtcaptcha\.com|friendlycaptcha\.(?:com|eu))$/.test(host) ||
    ((host === 'google.com' || host.endsWith('.google.com')) && (location.pathname || '').toLowerCase().startsWith('/recaptcha')) ||
    hrefLower.indexOf('/cdn-cgi/challenge-platform') !== -1 ||
    hrefLower.indexOf('__cf_chl_') !== -1;
  if (isCaptchaContext) return;
  if (!isTopFrame) return;

  if (window.__nimbleShieldsInstalled) return;
  window.__nimbleShieldsInstalled = true;

  const isYouTube = isTopFrame && (host === 'youtube.com' || host.endsWith('.youtube.com'));
  const isPinterest = isTopFrame && (host === 'pinterest.com' || host.endsWith('.pinterest.com'));

  function pageHasCaptchaChallenge() {
    try {
      return Boolean(
        document.querySelector(
          '#challenge-form, #turnstile-wrapper, .cf-turnstile, .g-recaptcha, .h-captcha, ' +
          'iframe[src*="challenges.cloudflare.com"], iframe[src*="/recaptcha/"], iframe[src*="hcaptcha.com"], ' +
          'iframe[src*="arkoselabs.com"], iframe[src*="captcha-delivery.com"]'
        )
      );
    } catch (_) {
      return false;
    }
  }

  let reportedCount = 0;
  function postMsg(payload) {
    if (reportedCount >= 120) return;
    reportedCount += 1;
    try {
      const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleShields;
      if (handler) {
        handler.postMessage(String(payload));
      } else if (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') {
        window.chrome.webview.postMessage('__nimble_shields__:' + String(payload));
      }
    } catch (_) {}
  }
  function reportBlock(domain) {
    postMsg('domain:' + (domain || host));
  }

  // Zero-overhead capture listener to report subresources cancelled by WebKit's native
  // C++ Content Blocker back to Rust (which verifies each URL against the active filter list).
  window.addEventListener('error', function(ev) {
    const el = ev && ev.target;
    if (!el || el === window) return;
    const raw = el.src || el.href;
    if (typeof raw === 'string' && raw.length > 0 && raw.length <= 2048) {
      postMsg('url:' + raw);
    }
  }, true);

  // Neutralize Adcash (`aclib.runPop`) and common popunder loader globals cleanly at DocumentStart.
  try {
    const noopPop = function() { reportBlock('acscdn.com'); };
    const aclibStub = Object.freeze({
      runPop: noopPop,
      runAutoTag: noopPop,
      runBanner: noopPop,
      runInterstitial: noopPop,
      runInPagePush: noopPop,
      runVideoSlider: noopPop,
      runPopunder: noopPop,
    });
    if (!('aclib' in window)) {
      Object.defineProperty(window, 'aclib', {
        configurable: false,
        enumerable: false,
        get: function() { return aclibStub; },
        set: function() { reportBlock('acscdn.com'); },
      });
    }
  } catch (_) {}

  // Helper checks for safe anti-popunder & click-hijack defense.
  const AD_POP_RE = /(?:acscdn\.com|adcash\.|usrpubtrck\.com|popads\.net|popcash\.net|propellerads\.com|onclickalgo\.com|onclickmax\.com|dolohen\.com|monetag\.com|alwingulla\.com|tzegilo\.com|glizauvo\.net|propu\.sh|adsterra\.com|highperformanceformat\.com|effectivegatecpm\.com|profitablegatecpm\.com|hilltopads\.|clickadu\.com|clickadilla\.com|galaksion\.com|exoclick\.com|tsyndicate\.com|magsrv\.com|realsrv\.com|pemsrv\.com|bidgear\.com|doublepimp\.com|s\.shopee\.|shope\.ee|invl\.io|invol\.co|\/afu\.php|\/popunder|\/pop\.php|[?&](?:zoneid|zone_id|clickid|click_id|bannerid)=)/i;
  const OAUTH_RE = /(?:accounts\.google\.com|appleid\.apple\.com|login\.microsoftonline\.com|login\.live\.com|github\.com|facebook\.com|discord\.com|pinterest\.com|auth0\.com|okta\.com|stripe\.com|paypal\.com|\/oauth|\/authorize|response_type=)/i;

  function parseUrlSafe(raw) {
    if (!raw || typeof raw !== 'string') return null;
    try { return new URL(raw, location.href); } catch (_) { return null; }
  }
  function isSameOriginUrl(parsed) {
    if (!parsed) return true;
    return parsed.origin === location.origin || parsed.protocol === 'about:' || parsed.protocol === 'blob:' || parsed.protocol === 'data:';
  }

  let lastTrustedTarget = null;
  let lastTrustedAt = 0;
  let lastHoverSweepAt = 0;

  function isClickTrapOverlay(el) {
    if (!isTopFrame || window.innerWidth < 400 || window.innerHeight < 300) return false;
    if (pageHasCaptchaChallenge()) return false;
    if (!el || el.nodeType !== 1 || el === document.body || el === document.documentElement) return false;
    if (document.readyState === 'loading') return false;
    const tag = el.tagName;
    if (tag !== 'A' && tag !== 'DIV' && tag !== 'INS' && tag !== 'IFRAME') return false;
    // Fast-path: real click-trap DIV/INS overlays are injected directly under body/html.
    // Never force getComputedStyle/getBoundingClientRect on deep app DOM nodes (e.g. Figma, React SPAs).
    if (tag === 'DIV' || tag === 'INS') {
      const parent = el.parentElement;
      if (parent !== document.body && parent !== document.documentElement) return false;
    }
    // Fast-path: never touch real modals, dialogs, media players, or elements with visible text.
    if (el.getAttribute && (el.getAttribute('role') === 'dialog' || el.getAttribute('aria-modal') === 'true' || el.getAttribute('role') === 'application')) return false;
    if (tag !== 'IFRAME' && el.children && el.children.length > 0 && tag !== 'A') return false;
    if (tag !== 'IFRAME' && el.textContent && el.textContent.trim().length > 0) return false;

    const style = window.getComputedStyle(el);
    const pos = style.position;
    if (pos !== 'fixed' && pos !== 'absolute') return false;
    const z = parseInt(style.zIndex, 10) || 0;
    if (z < 999) return false;
    const opacity = parseFloat(style.opacity);
    const bg = style.backgroundColor || '';
    const isTransparent = opacity <= 0.05 || bg === 'rgba(0, 0, 0, 0)' || bg === 'transparent';
    if (!isTransparent) return false;

    const rect = el.getBoundingClientRect();
    const coversViewport = rect.width >= window.innerWidth * 0.45 && rect.height >= window.innerHeight * 0.45;
    if (!coversViewport) return false;

    if (tag === 'A') {
      const href = el.getAttribute('href') || '';
      const parsed = parseUrlSafe(href);
      return !href || (parsed && !isSameOriginUrl(parsed) && !OAUTH_RE.test(parsed.href));
    }
    if (tag === 'IFRAME') {
      const src = el.getAttribute('src') || '';
      const parsed = parseUrlSafe(src);
      return !src || src === 'about:blank' || (parsed && !isSameOriginUrl(parsed) && AD_POP_RE.test(parsed.href));
    }
    // Transparent empty DIV/INS covering the viewport at z-index >= 999 (Monetag / Adcash / PopAds click-trap).
    return opacity <= 0.05 || z >= 9999;
  }

  function neutralizeOverlay(el, ev, forwardClick) {
    const href = (el.getAttribute && (el.getAttribute('href') || el.getAttribute('src'))) || '';
    const parsed = parseUrlSafe(href);
    try { el.remove(); } catch (_) {}
    reportBlock((parsed && parsed.hostname) || host);
    if (ev) {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      if (forwardClick && typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
        const under = document.elementFromPoint(ev.clientX, ev.clientY);
        if (under && under !== document.body && under !== document.documentElement && !isClickTrapOverlay(under)) {
          lastTrustedTarget = under;
          lastTrustedAt = Date.now();
          try { under.click(); } catch (_) {}
        }
      }
    }
  }

  function recordInteraction(ev) {
    if (!ev || ev.isTrusted === false) return;
    lastTrustedTarget = ev.target || null;
    lastTrustedAt = Date.now();

    const el = ev.target;
    if (el && el.nodeType === 1) {
      try {
        if (isClickTrapOverlay(el)) {
          // On pointerdown remove the trap before mouseup/click; on click also forward click underneath.
          neutralizeOverlay(el, ev, ev.type === 'click');
        }
      } catch (_) {}
    }
  }

  // Proactively strip invisible full-screen click-traps on hover so the very first click reaches the site.
  window.addEventListener('pointermove', function(ev) {
    if (document.readyState === 'loading') return;
    const now = Date.now();
    if (now - lastHoverSweepAt < 500) return;
    lastHoverSweepAt = now;
    const el = ev && ev.target;
    if (el && el.nodeType === 1) {
      try {
        if (isClickTrapOverlay(el)) neutralizeOverlay(el, null, false);
      } catch (_) {}
    }
  }, { passive: true, capture: true });
  window.addEventListener('pointerdown', recordInteraction, true);
  window.addEventListener('click', recordInteraction, true);

  function clickedInteractiveElement(targetHost) {
    if (!lastTrustedTarget || Date.now() - lastTrustedAt > 2000) return false;
    try {
      const el = lastTrustedTarget.nodeType === 1 ? lastTrustedTarget : lastTrustedTarget.parentElement;
      if (!el || !el.closest) return false;
      const anchor = el.closest('a[href]');
      if (anchor) {
        const aUrl = parseUrlSafe(anchor.getAttribute('href'));
        if (aUrl && (!targetHost || aUrl.hostname === targetHost)) return true;
      }
      return !!el.closest('button, [role="button"], [role="link"], input[type="button"], input[type="submit"]');
    } catch (_) {
      return false;
    }
  }

  // Wrap window.open to block ad/popunder scripts while preserving OAuth and genuine buttons/links.
  try {
    const origOpen = window.open;
    if (typeof origOpen === 'function') {
      window.open = function(url, target, features) {
        const raw = url == null ? '' : String(url).trim();
        if (raw && AD_POP_RE.test(raw)) {
          const parsed = parseUrlSafe(raw);
          reportBlock((parsed && parsed.hostname) || host);
          return null;
        }
        const parsed = parseUrlSafe(raw);
        if (parsed && !isSameOriginUrl(parsed) && !OAUTH_RE.test(parsed.href)) {
          if (!clickedInteractiveElement(parsed.hostname)) {
            reportBlock(parsed.hostname || host);
            return null;
          }
        }
        return origOpen.apply(this, arguments);
      };
    }
  } catch (_) {}

  // Block synthetic detached/invisible `<a target="_blank">.click()` popunders (suv5/Monetag trick).
  try {
    const origAnchorClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function() {
      try {
        if (!this.hasAttribute('download')) {
          const raw = this.getAttribute('href') || this.href || '';
          const parsed = parseUrlSafe(raw);
          if (parsed && !isSameOriginUrl(parsed) && !OAUTH_RE.test(parsed.href)) {
            if (AD_POP_RE.test(parsed.href)) {
              reportBlock(parsed.hostname || host);
              return;
            }
            const opensNewTab = (this.target || '').toLowerCase() === '_blank';
            const detached = !this.isConnected;
            let invisible = false;
            if (!detached) {
              const r = this.getBoundingClientRect();
              invisible = r.width < 2 || r.height < 2;
            }
            if (opensNewTab && (detached || invisible) && !clickedInteractiveElement(parsed.hostname)) {
              reportBlock(parsed.hostname || host);
              return;
            }
          }
        }
      } catch (_) {}
      return origAnchorClick.apply(this, arguments);
    };
  } catch (_) {}

  if (!isYouTube && !isPinterest) return;

  if (isYouTube) {
    const pruneAdKeys = (obj) => {
      if (!obj || typeof obj !== 'object') return false;
      let removed = false;
      for (const key of ['adPlacements', 'playerAds', 'adSlots', 'adBreakHeartbeatParams']) {
        if (key in obj) {
          delete obj[key];
          removed = true;
        }
      }
      return removed;
    };

    // Prune ytInitialPlayerResponse as soon as YouTube defines it.
    let initialResp;
    try {
      Object.defineProperty(window, 'ytInitialPlayerResponse', {
        configurable: true,
        get() { return initialResp; },
        set(val) {
          if (pruneAdKeys(val)) reportBlock('youtube.com');
          initialResp = val;
        }
      });
    } catch (_) {}

    // Prune ads from /youtubei/v1/player JSON responses only (never the InnerTube watch-next
    // endpoint, which serves comments, recommendations, and SPA watch transitions). Always clone
    // headers without stale `content-encoding`/`content-length` and preserve `res.url` so
    // YouTube's Polymer client never chokes on corrupted decompressed responses.
    const origFetch = window.fetch;
    if (typeof origFetch === 'function') {
      window.fetch = function(input, init) {
        const url = typeof input === 'string' ? input : (input && input.url) || '';
        const resPromise = origFetch.apply(this, arguments);
        if (url.includes('/youtubei/v1/player')) {
          return resPromise.then((res) => {
            try {
              if (!res || !res.ok) return res;
              const cloned = res.clone();
              return cloned.json().then((data) => {
                if (!pruneAdKeys(data)) return res;
                reportBlock('youtube.com');
                const headers = new Headers(res.headers);
                headers.delete('content-encoding');
                headers.delete('content-length');
                const patched = new Response(JSON.stringify(data), {
                  status: res.status,
                  statusText: res.statusText,
                  headers,
                });
                try {
                  Object.defineProperty(patched, 'url', { value: res.url });
                } catch (_) {}
                return patched;
              }).catch(() => res);
            } catch (_) {
              return res;
            }
          });
        }
        return resPromise;
      };
    }

    // Fallback: observe ONLY `.html5-video-player`'s own `class` attribute (never `document.body`
    // with `subtree: true`) so an active ad is cleanly muted + skipped without spamming DOM/MSE
    // or breaking content playback after the ad finishes.
"#,
    include_str!("youtubePlayer.js"),
    r#"
  }

  if (isPinterest) {
    // Debounced, scroll-safe promoted-pin hiding: never run synchronous full-DOM queries
    // mid-scroll and avoid `display: none` which breaks Pinterest's virtualized masonry math.
    let sweepTimer = 0;
    let lastScrollAt = 0;
    const hidePromoted = () => {
      sweepTimer = 0;
      if (Date.now() - lastScrollAt < 240) {
        sweepTimer = window.setTimeout(hidePromoted, 260);
        return;
      }
      const badges = document.querySelectorAll('[data-test-id="promoted-badge"], [data-test-id="pin-promoted"]');
      for (const el of badges) {
        const card = el.closest('[data-test-id="pin"], [role="listitem"]') || el;
        if (card.dataset && card.dataset.nimblePromotedHidden === '1') continue;
        if (card.dataset) card.dataset.nimblePromotedHidden = '1';
        card.style.visibility = 'hidden';
        card.style.pointerEvents = 'none';
        reportBlock('ads.pinterest.com');
      }
    };
    const scheduleSweep = () => {
      if (sweepTimer) return;
      sweepTimer = window.setTimeout(hidePromoted, 250);
    };
    window.addEventListener('scroll', () => { lastScrollAt = Date.now(); }, { passive: true, capture: true });
    const observer = new MutationObserver(scheduleSweep);
    const startObserver = () => {
      if (document.body) {
        observer.observe(document.body, { childList: true, subtree: true });
        scheduleSweep();
      }
    };
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', startObserver, { once: true });
    } else {
      startObserver();
    }
  }
})();"#
);

/// Isolated-world Linux WebKitGTK Shields scriptlet (`NIMBLE_INTERNAL_WORLD`).
///
/// Runs completely outside the webpage's main JS world so websites and CAPTCHA / anti-bot
/// challenges (Cloudflare Turnstile, Google reCAPTCHA, hCaptcha, DataDome, Arkose, AWS WAF)
/// never observe `window.webkit.messageHandlers`, custom `window.__nimble*` properties, or
/// monkey-patched native prototypes (`window.open`, `HTMLAnchorElement.prototype.click`, etc.).
/// Native WebKit Content Blocker + `WebView::create` / `decide-policy` handle network and
/// popunder blocking at the browser layer.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const LINUX_SHIELDS_ISOLATED_JS: &str = concat!(
    r#"(function() {
  if (window.__nimbleShieldsIsolatedInstalled) return;
  window.__nimbleShieldsIsolatedInstalled = true;

  const isTopFrame = (function() {
    try { return window === window.top; } catch (_) { return false; }
  })();
  const host = (location.hostname || '').toLowerCase();
  const hrefLower = (location.href || '').toLowerCase();
  const isCaptchaContext =
    /(?:^|\.)(?:challenges\.cloudflare\.com|recaptcha\.net|hcaptcha\.com|arkoselabs\.com|funcaptcha\.com|captcha-delivery\.com|datadome\.co|awswaf\.com|geetest\.com|mtcaptcha\.com|friendlycaptcha\.(?:com|eu))$/.test(host) ||
    ((host === 'google.com' || host.endsWith('.google.com')) && (location.pathname || '').toLowerCase().startsWith('/recaptcha')) ||
    hrefLower.indexOf('/cdn-cgi/challenge-platform') !== -1 ||
    hrefLower.indexOf('__cf_chl_') !== -1;

  const isYouTube = isTopFrame && (host === 'youtube.com' || host.endsWith('.youtube.com'));
  const isPinterest = isTopFrame && (host === 'pinterest.com' || host.endsWith('.pinterest.com'));

  let reportedCount = 0;
  function postMsg(payload) {
    if (reportedCount >= 120) return;
    reportedCount += 1;
    try {
      const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nimbleShields;
      if (handler) handler.postMessage(String(payload));
    } catch (_) {}
  }
  function reportBlock(domain) {
    postMsg('domain:' + (domain || host));
  }

  // Report subresources cancelled by WebKit's native C++ Content Blocker back to Rust.
  window.addEventListener('error', function(ev) {
    const el = ev && ev.target;
    if (!el || el === window) return;
    const raw = el.src || el.href;
    if (typeof raw === 'string' && raw.length > 0 && raw.length <= 2048) {
      postMsg('url:' + raw);
    }
  }, true);

  if (isCaptchaContext) return;

  if (isTopFrame) {
    const AD_POP_RE = /(?:acscdn\.com|adcash\.|usrpubtrck\.com|popads\.net|popcash\.net|propellerads\.com|onclickalgo\.com|onclickmax\.com|dolohen\.com|monetag\.com|alwingulla\.com|tzegilo\.com|glizauvo\.net|propu\.sh|adsterra\.com|highperformanceformat\.com|effectivegatecpm\.com|profitablegatecpm\.com|hilltopads\.|clickadu\.com|clickadilla\.com|galaksion\.com|exoclick\.com|tsyndicate\.com|magsrv\.com|realsrv\.com|pemsrv\.com|bidgear\.com|doublepimp\.com|s\.shopee\.|shope\.ee|invl\.io|invol\.co|\/afu\.php|\/popunder|\/pop\.php|[?&](?:zoneid|zone_id|clickid|click_id|bannerid)=)/i;
    const OAUTH_RE = /(?:accounts\.google\.com|appleid\.apple\.com|login\.microsoftonline\.com|login\.live\.com|github\.com|facebook\.com|discord\.com|pinterest\.com|challenges\.cloudflare\.com|recaptcha\.net|hcaptcha\.com|auth0\.com|okta\.com|stripe\.com|paypal\.com|\/oauth|\/authorize|response_type=)/i;

    function parseUrlSafe(raw) {
      if (!raw || typeof raw !== 'string') return null;
      try { return new URL(raw, location.href); } catch (_) { return null; }
    }
    function isSameOriginUrl(parsed) {
      if (!parsed) return true;
      return parsed.origin === location.origin || parsed.protocol === 'about:' || parsed.protocol === 'blob:' || parsed.protocol === 'data:';
    }
    function pageHasCaptchaChallenge() {
      try {
        return Boolean(
          document.querySelector(
            '#challenge-form, #turnstile-wrapper, .cf-turnstile, .g-recaptcha, .h-captcha, ' +
            'iframe[src*="challenges.cloudflare.com"], iframe[src*="/recaptcha/"], iframe[src*="hcaptcha.com"], ' +
            'iframe[src*="arkoselabs.com"], iframe[src*="captcha-delivery.com"]'
          )
        );
      } catch (_) {
        return false;
      }
    }

    let lastHoverSweepAt = 0;

    function isClickTrapOverlay(el) {
      if (window.innerWidth < 400 || window.innerHeight < 300) return false;
      if (pageHasCaptchaChallenge()) return false;
      if (!el || el.nodeType !== 1 || el === document.body || el === document.documentElement) return false;
      if (document.readyState === 'loading') return false;
      const tag = el.tagName;
      if (tag !== 'A' && tag !== 'DIV' && tag !== 'INS' && tag !== 'IFRAME') return false;
      if (tag === 'DIV' || tag === 'INS') {
        const parent = el.parentElement;
        if (parent !== document.body && parent !== document.documentElement) return false;
      }
      if (el.getAttribute && (el.getAttribute('role') === 'dialog' || el.getAttribute('aria-modal') === 'true' || el.getAttribute('role') === 'application')) return false;
      if (tag !== 'IFRAME' && el.children && el.children.length > 0 && tag !== 'A') return false;
      if (tag !== 'IFRAME' && el.textContent && el.textContent.trim().length > 0) return false;

      const style = window.getComputedStyle(el);
      const pos = style.position;
      if (pos !== 'fixed' && pos !== 'absolute') return false;
      const z = parseInt(style.zIndex, 10) || 0;
      if (z < 999) return false;
      const opacity = parseFloat(style.opacity);
      const bg = style.backgroundColor || '';
      const isTransparent = opacity <= 0.05 || bg === 'rgba(0, 0, 0, 0)' || bg === 'transparent';
      if (!isTransparent) return false;

      const rect = el.getBoundingClientRect();
      const coversViewport = rect.width >= window.innerWidth * 0.45 && rect.height >= window.innerHeight * 0.45;
      if (!coversViewport) return false;

      if (tag === 'A') {
        const href = el.getAttribute('href') || '';
        const parsed = parseUrlSafe(href);
        return !href || (parsed && !isSameOriginUrl(parsed) && !OAUTH_RE.test(parsed.href));
      }
      if (tag === 'IFRAME') {
        const src = el.getAttribute('src') || '';
        const parsed = parseUrlSafe(src);
        return !src || src === 'about:blank' || (parsed && !isSameOriginUrl(parsed) && AD_POP_RE.test(parsed.href));
      }
      return opacity <= 0.05 || z >= 9999;
    }

    function neutralizeOverlay(el, ev, forwardClick) {
      const href = (el.getAttribute && (el.getAttribute('href') || el.getAttribute('src'))) || '';
      const parsed = parseUrlSafe(href);
      try { el.remove(); } catch (_) {}
      reportBlock((parsed && parsed.hostname) || host);
      if (ev) {
        ev.preventDefault();
        ev.stopImmediatePropagation();
        if (forwardClick && typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
          const under = document.elementFromPoint(ev.clientX, ev.clientY);
          if (under && under !== document.body && under !== document.documentElement && !isClickTrapOverlay(under)) {
            try { under.click(); } catch (_) {}
          }
        }
      }
    }

    function handleInteraction(ev) {
      if (!ev || ev.isTrusted === false) return;
      const el = ev.target;
      if (el && el.nodeType === 1) {
        try {
          if (isClickTrapOverlay(el)) {
            neutralizeOverlay(el, ev, ev.type === 'click');
          }
        } catch (_) {}
      }
    }

    window.addEventListener('pointermove', function(ev) {
      if (document.readyState === 'loading') return;
      const now = Date.now();
      if (now - lastHoverSweepAt < 500) return;
      lastHoverSweepAt = now;
      const el = ev && ev.target;
      if (el && el.nodeType === 1) {
        try {
          if (isClickTrapOverlay(el)) neutralizeOverlay(el, null, false);
        } catch (_) {}
      }
    }, { passive: true, capture: true });
    window.addEventListener('pointerdown', handleInteraction, true);
    window.addEventListener('click', handleInteraction, true);
  }

  if (isYouTube) {
    document.addEventListener('__nimble_shields_yt_block', function() {
      reportBlock('youtube.com');
    });

"#,
    include_str!("youtubePlayer.js"),
    r#"
  }

  if (isPinterest) {
    let sweepTimer = 0;
    let lastScrollAt = 0;
    const hidePromoted = () => {
      sweepTimer = 0;
      if (Date.now() - lastScrollAt < 240) {
        sweepTimer = window.setTimeout(hidePromoted, 260);
        return;
      }
      const badges = document.querySelectorAll('[data-test-id="promoted-badge"], [data-test-id="pin-promoted"]');
      for (const el of badges) {
        const card = el.closest('[data-test-id="pin"], [role="listitem"]') || el;
        if (card.dataset && card.dataset.nimblePromotedHidden === '1') continue;
        if (card.dataset) card.dataset.nimblePromotedHidden = '1';
        card.style.visibility = 'hidden';
        card.style.pointerEvents = 'none';
        reportBlock('ads.pinterest.com');
      }
    };
    const scheduleSweep = () => {
      if (sweepTimer) return;
      sweepTimer = window.setTimeout(hidePromoted, 250);
    };
    window.addEventListener('scroll', () => { lastScrollAt = Date.now(); }, { passive: true, capture: true });
    const observer = new MutationObserver(scheduleSweep);
    const startObserver = () => {
      if (document.body) {
        observer.observe(document.body, { childList: true, subtree: true });
        scheduleSweep();
      }
    };
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', startObserver, { once: true });
    } else {
      startObserver();
    }
  }
})();"#
);

/// Narrow YouTube-only main-world scriptlet on Linux (`allow_list` restricted strictly to
/// `youtube.com` / `*.youtube.com` top frames) to prune `ytInitialPlayerResponse` and
/// `/youtubei/v1/player` ad payloads without ever touching any other site or CAPTCHA frame.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const YOUTUBE_ADBLOCK_MAIN_WORLD_JS: &str = r#"(function() {
  const host = (location.hostname || '').toLowerCase();
  if (host !== 'youtube.com' && !host.endsWith('.youtube.com')) return;
  const mark = Symbol.for('nimble.yt.adprune');
  if (window[mark]) return;
  window[mark] = true;

  const notifyBlock = () => {
    try { document.dispatchEvent(new Event('__nimble_shields_yt_block')); } catch (_) {}
  };
  const pruneAdKeys = (obj) => {
    if (!obj || typeof obj !== 'object') return false;
    let removed = false;
    for (const key of ['adPlacements', 'playerAds', 'adSlots', 'adBreakHeartbeatParams']) {
      if (key in obj) {
        delete obj[key];
        removed = true;
      }
    }
    return removed;
  };

  let initialResp;
  try {
    Object.defineProperty(window, 'ytInitialPlayerResponse', {
      configurable: true,
      get() { return initialResp; },
      set(val) {
        if (pruneAdKeys(val)) notifyBlock();
        initialResp = val;
      }
    });
  } catch (_) {}

  const origFetch = window.fetch;
  if (typeof origFetch === 'function') {
    window.fetch = function(input, init) {
      const url = typeof input === 'string' ? input : (input && input.url) || '';
      const resPromise = origFetch.apply(this, arguments);
      if (url.includes('/youtubei/v1/player')) {
        return resPromise.then((res) => {
          try {
            if (!res || !res.ok) return res;
            const cloned = res.clone();
            return cloned.json().then((data) => {
              if (!pruneAdKeys(data)) return res;
              notifyBlock();
              const headers = new Headers(res.headers);
              headers.delete('content-encoding');
              headers.delete('content-length');
              const patched = new Response(JSON.stringify(data), {
                status: res.status,
                statusText: res.statusText,
                headers,
              });
              try {
                Object.defineProperty(patched, 'url', { value: res.url });
              } catch (_) {}
              return patched;
            }).catch(() => res);
          } catch (_) {
            return res;
          }
        });
      }
      return resPromise;
    };
  }
})();"#;

#[cfg(target_os = "linux")]
pub mod linux {
    use super::*;
    use glib::translate::{FromGlibPtrFull, ToGlibPtr};
    use std::cell::{Cell, RefCell};
    use std::ffi::{CStr, CString};
    use std::path::PathBuf;
    use std::ptr::{self, NonNull};
    use std::rc::Rc;
    use std::time::Duration;
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManager, UserContentManagerExt, UserScript,
        UserScriptInjectionTime, UserStyleLevel, UserStyleSheet, ffi,
    };

    const FILTER_STORE_SYNC_TIMEOUT: Duration = Duration::from_secs(5);

    fn wait_for_filter_slot(
        result_slot: &Rc<RefCell<Option<Result<ContentFilter, String>>>>,
        op_name: &str,
    ) -> Result<ContentFilter, String> {
        let main = glib::MainContext::default();
        let timed_out = Rc::new(Cell::new(false));
        let timed_out_inner = Rc::clone(&timed_out);
        let timeout_id = glib::timeout_add_local_once(FILTER_STORE_SYNC_TIMEOUT, move || {
            timed_out_inner.set(true);
            glib::MainContext::default().wakeup();
        });
        while result_slot.borrow().is_none() && !timed_out.get() {
            main.iteration(true);
        }
        if !timed_out.get() {
            timeout_id.remove();
        }
        result_slot
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Err(format!("content filter {op_name} timed out")))
    }

    /// Safe refcounted wrapper around `WebKitUserContentFilter`.
    pub struct ContentFilter(NonNull<ffi::WebKitUserContentFilter>);

    impl Clone for ContentFilter {
        fn clone(&self) -> Self {
            unsafe {
                let ptr = ffi::webkit_user_content_filter_ref(self.0.as_ptr());
                Self(NonNull::new(ptr).expect("webkit_user_content_filter_ref returned null"))
            }
        }
    }

    impl Drop for ContentFilter {
        fn drop(&mut self) {
            unsafe {
                ffi::webkit_user_content_filter_unref(self.0.as_ptr());
            }
        }
    }

    /// Safe wrapper around `WebKitUserContentFilterStore`.
    pub struct ContentFilterStore(NonNull<ffi::WebKitUserContentFilterStore>);

    impl Clone for ContentFilterStore {
        fn clone(&self) -> Self {
            unsafe {
                let ptr = glib::gobject_ffi::g_object_ref(self.0.as_ptr() as *mut _)
                    as *mut ffi::WebKitUserContentFilterStore;
                Self(NonNull::new(ptr).expect("g_object_ref returned null"))
            }
        }
    }

    impl Drop for ContentFilterStore {
        fn drop(&mut self) {
            unsafe {
                glib::gobject_ffi::g_object_unref(self.0.as_ptr() as *mut _);
            }
        }
    }

    impl ContentFilterStore {
        pub fn new(storage_dir: &Path) -> Result<Self, String> {
            let _ = fs::create_dir_all(storage_dir);
            let c_path = CString::new(storage_dir.to_string_lossy().as_bytes())
                .map_err(|err| format!("invalid content filter store path: {err}"))?;
            let raw = unsafe { ffi::webkit_user_content_filter_store_new(c_path.as_ptr()) };
            NonNull::new(raw)
                .map(Self)
                .ok_or_else(|| "webkit_user_content_filter_store_new returned null".to_string())
        }

        pub fn load_sync(&self, identifier: &str) -> Result<ContentFilter, String> {
            let c_id = CString::new(identifier)
                .map_err(|err| format!("invalid filter identifier: {err}"))?;
            let result_slot: Rc<RefCell<Option<Result<ContentFilter, String>>>> =
                Rc::new(RefCell::new(None));
            let user_data = Box::into_raw(Box::new(Rc::clone(&result_slot)));

            unsafe extern "C" fn on_load_ready(
                source: *mut glib::gobject_ffi::GObject,
                res: *mut gio::ffi::GAsyncResult,
                user_data: glib::ffi::gpointer,
            ) {
                let slot = unsafe {
                    Box::from_raw(
                        user_data as *mut Rc<RefCell<Option<Result<ContentFilter, String>>>>,
                    )
                };
                let mut err: *mut glib::ffi::GError = ptr::null_mut();
                let filter_ptr = unsafe {
                    ffi::webkit_user_content_filter_store_load_finish(
                        source as *mut ffi::WebKitUserContentFilterStore,
                        res,
                        &mut err,
                    )
                };
                let outcome = if !err.is_null() {
                    let gerr = unsafe { glib::Error::from_glib_full(err) };
                    Err(gerr.to_string())
                } else if let Some(nn) = NonNull::new(filter_ptr) {
                    Ok(ContentFilter(nn))
                } else {
                    Err("load_finish returned null filter".to_string())
                };
                *slot.borrow_mut() = Some(outcome);
            }

            unsafe {
                ffi::webkit_user_content_filter_store_load(
                    self.0.as_ptr(),
                    c_id.as_ptr(),
                    ptr::null_mut(),
                    Some(on_load_ready),
                    user_data as glib::ffi::gpointer,
                );
            }

            wait_for_filter_slot(&result_slot, "load")
        }

        pub fn save_sync(
            &self,
            identifier: &str,
            json_bytes: &[u8],
        ) -> Result<ContentFilter, String> {
            let c_id = CString::new(identifier)
                .map_err(|err| format!("invalid filter identifier: {err}"))?;
            let gbytes = glib::Bytes::from(json_bytes);
            let result_slot: Rc<RefCell<Option<Result<ContentFilter, String>>>> =
                Rc::new(RefCell::new(None));
            let user_data = Box::into_raw(Box::new(Rc::clone(&result_slot)));

            unsafe extern "C" fn on_save_ready(
                source: *mut glib::gobject_ffi::GObject,
                res: *mut gio::ffi::GAsyncResult,
                user_data: glib::ffi::gpointer,
            ) {
                let slot = unsafe {
                    Box::from_raw(
                        user_data as *mut Rc<RefCell<Option<Result<ContentFilter, String>>>>,
                    )
                };
                let mut err: *mut glib::ffi::GError = ptr::null_mut();
                let filter_ptr = unsafe {
                    ffi::webkit_user_content_filter_store_save_finish(
                        source as *mut ffi::WebKitUserContentFilterStore,
                        res,
                        &mut err,
                    )
                };
                let outcome = if !err.is_null() {
                    let gerr = unsafe { glib::Error::from_glib_full(err) };
                    Err(gerr.to_string())
                } else if let Some(nn) = NonNull::new(filter_ptr) {
                    Ok(ContentFilter(nn))
                } else {
                    Err("save_finish returned null filter".to_string())
                };
                *slot.borrow_mut() = Some(outcome);
            }

            unsafe {
                ffi::webkit_user_content_filter_store_save(
                    self.0.as_ptr(),
                    c_id.as_ptr(),
                    gbytes.to_glib_none().0,
                    ptr::null_mut(),
                    Some(on_save_ready),
                    user_data as glib::ffi::gpointer,
                );
            }

            wait_for_filter_slot(&result_slot, "save")
        }

        pub fn load_or_save_sync(
            &self,
            identifier: &str,
            json_bytes: &[u8],
        ) -> Result<ContentFilter, String> {
            self.load_sync(identifier)
                .or_else(|_| self.save_sync(identifier, json_bytes))
        }

        /// Non-blocking async compile & save into `WebKitUserContentFilterStore` (never spins
        /// a nested GLib main loop or freezes the UI thread on large EasyList/uBO chunks).
        pub fn save_async(
            &self,
            identifier: &str,
            json_bytes: &[u8],
            on_done: impl FnOnce(Result<ContentFilter, String>) + 'static,
        ) {
            let Ok(c_id) = CString::new(identifier) else {
                on_done(Err("invalid filter identifier".to_string()));
                return;
            };
            let gbytes = glib::Bytes::from(json_bytes);
            type BoxedCb = Box<dyn FnOnce(Result<ContentFilter, String>)>;
            let user_data = Box::into_raw(Box::new(Box::new(on_done) as BoxedCb));

            unsafe extern "C" fn on_save_async_ready(
                source: *mut glib::gobject_ffi::GObject,
                res: *mut gio::ffi::GAsyncResult,
                user_data: glib::ffi::gpointer,
            ) {
                let cb = unsafe { Box::from_raw(user_data as *mut BoxedCb) };
                let mut err: *mut glib::ffi::GError = ptr::null_mut();
                let filter_ptr = unsafe {
                    ffi::webkit_user_content_filter_store_save_finish(
                        source as *mut ffi::WebKitUserContentFilterStore,
                        res,
                        &mut err,
                    )
                };
                let outcome = if !err.is_null() {
                    let gerr = unsafe { glib::Error::from_glib_full(err) };
                    Err(gerr.to_string())
                } else if let Some(nn) = NonNull::new(filter_ptr) {
                    Ok(ContentFilter(nn))
                } else {
                    Err("save_finish returned null filter".to_string())
                };
                cb(outcome);
            }

            unsafe {
                ffi::webkit_user_content_filter_store_save(
                    self.0.as_ptr(),
                    c_id.as_ptr(),
                    gbytes.to_glib_none().0,
                    ptr::null_mut(),
                    Some(on_save_async_ready),
                    user_data as glib::ffi::gpointer,
                );
            }
        }
    }

    pub fn add_filter_to_manager(manager: &UserContentManager, filter: &ContentFilter) {
        unsafe {
            ffi::webkit_user_content_manager_add_filter(
                manager.to_glib_none().0,
                filter.0.as_ptr(),
            );
        }
    }

    #[allow(dead_code)]
    pub fn filter_identifier(filter: &ContentFilter) -> Option<String> {
        unsafe {
            let ptr = ffi::webkit_user_content_filter_get_identifier(filter.0.as_ptr());
            if ptr.is_null() {
                None
            } else {
                Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
            }
        }
    }

    pub struct CompiledShieldsEngine {
        store_dir: PathBuf,
        lists_dir: PathBuf,
        store: ContentFilterStore,
        standard_fallback: ContentFilter,
        standard_chunks: Vec<ContentFilter>,
        standard_chunks_fp: String,
        compiling_standard_fp: Option<String>,
        strict_fallback: Option<ContentFilter>,
        strict_chunks: Vec<ContentFilter>,
        strict_chunks_fp: String,
        compiling_strict_fp: Option<String>,
        https_upgrade: Option<ContentFilter>,
        block_scripts: Option<ContentFilter>,
        block_3p_cookies: Option<ContentFilter>,
        custom: Option<ContentFilter>,
        custom_domains: HashSet<String>,
        custom_source: String,
        enabled_lists: Vec<String>,
        generation: u64,
        isolated_script: UserScript,
        youtube_main_script: UserScript,
        selection_style: UserStyleSheet,
    }

    type OnChunksReadyCallback = Box<dyn Fn(bool)>;

    thread_local! {
        static ENGINE: RefCell<Option<CompiledShieldsEngine>> = const { RefCell::new(None) };
        static ON_CHUNKS_READY: RefCell<Option<OnChunksReadyCallback>> = const { RefCell::new(None) };
    }

    pub fn set_on_chunks_ready_callback(cb: impl Fn(bool) + 'static) {
        ON_CHUNKS_READY.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(cb));
        });
    }

    const CHUNK_INDEX_SCHEMA: &str = "v2";

    fn try_load_newest_cached_chunks(
        store: &ContentFilterStore,
        store_dir: &Path,
        level_tag: &str,
    ) -> Option<(String, Vec<ContentFilter>)> {
        let prefix = format!("nimble-chunks-{CHUNK_INDEX_SCHEMA}-{level_tag}-");
        let mut candidates: Vec<(std::time::SystemTime, String, PathBuf)> = fs::read_dir(store_dir)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let s = name.to_str()?;
                let fp = s.strip_prefix(&prefix)?.strip_suffix(".json")?.to_string();
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, fp, entry.path()))
            })
            .collect();
        candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, fp, _) in candidates {
            if let Some(loaded) = try_load_cached_chunks(store, store_dir, level_tag, &fp) {
                return Some((fp, loaded));
            }
        }
        None
    }

    fn chunk_index_path(store_dir: &Path, level_tag: &str, fp: &str) -> PathBuf {
        store_dir.join(format!(
            "nimble-chunks-{CHUNK_INDEX_SCHEMA}-{level_tag}-{fp}.json"
        ))
    }

    fn prune_stale_webkit_chunks(store_dir: &Path, level_tag: &str, active_fp: &str) {
        let Ok(entries) = fs::read_dir(store_dir) else {
            return;
        };
        let active_idx = format!("nimble-chunks-{CHUNK_INDEX_SCHEMA}-{level_tag}-{active_fp}.json");
        let active_rule_prefix = format!("ContentRuleList-nimble-ab-{level_tag}-{active_fp}-");
        let any_level_rule_prefix = format!("ContentRuleList-nimble-ab-{level_tag}-");
        let legacy_idx_prefix = format!("nimble-chunks-{level_tag}-");
        let v2_idx_prefix = format!("nimble-chunks-{CHUNK_INDEX_SCHEMA}-{level_tag}-");

        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(s) = name.to_str() else {
                continue;
            };
            let is_stale_idx = (s.starts_with(&legacy_idx_prefix) || s.starts_with(&v2_idx_prefix))
                && s.ends_with(".json")
                && s != active_idx;
            let is_stale_rule =
                s.starts_with(&any_level_rule_prefix) && !s.starts_with(&active_rule_prefix);
            let is_ancient_fallback = matches!(
                s,
                "ContentRuleList-nimble-shields-standard-v1"
                    | "ContentRuleList-nimble-shields-standard-v2"
                    | "ContentRuleList-nimble-shields-standard-v3"
                    | "ContentRuleList-nimble-shields-strict-v1"
            );
            if is_stale_idx || is_stale_rule || is_ancient_fallback {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn try_load_cached_chunks(
        store: &ContentFilterStore,
        store_dir: &Path,
        level_tag: &str,
        fp: &str,
    ) -> Option<Vec<ContentFilter>> {
        let idx_path = chunk_index_path(store_dir, level_tag, fp);
        let raw = fs::read_to_string(&idx_path).ok()?;
        let ids: Vec<String> = serde_json::from_str(&raw).ok()?;
        if ids.is_empty() {
            return None;
        }
        let mut loaded = Vec::with_capacity(ids.len());
        for id in ids {
            let filter = store.load_sync(&id).ok()?;
            loaded.push(filter);
        }
        Some(loaded)
    }

    fn save_chunks_sequentially(
        store: ContentFilterStore,
        store_dir: PathBuf,
        level: BlockingLevel,
        fp: String,
        mut pending: std::collections::VecDeque<crate::adblock_engine::WebKitFilterChunk>,
        mut compiled: Vec<ContentFilter>,
        mut saved_ids: Vec<String>,
    ) {
        let level_tag = match level {
            BlockingLevel::Standard => "std",
            BlockingLevel::Strict => "strict",
            BlockingLevel::Off => return,
        };
        let Some(chunk) = pending.pop_front() else {
            if !compiled.is_empty() {
                if let Ok(idx_json) = serde_json::to_vec(&saved_ids) {
                    let _ = crate::platform::paths::write_private_file_atomic(
                        &chunk_index_path(&store_dir, level_tag, &fp),
                        &idx_json,
                    );
                }
                prune_stale_webkit_chunks(&store_dir, level_tag, &fp);
                let installed = ENGINE.with(|slot| {
                    let mut borrow = slot.borrow_mut();
                    let engine = borrow.as_mut()?;
                    match level {
                        BlockingLevel::Standard => {
                            if engine.compiling_standard_fp.as_deref() == Some(fp.as_str()) {
                                let was_fallback = engine.standard_chunks.is_empty();
                                engine.standard_chunks = compiled;
                                engine.standard_chunks_fp = fp.clone();
                                engine.compiling_standard_fp = None;
                                engine.generation = engine.generation.wrapping_add(1);
                                return Some(was_fallback);
                            }
                        }
                        BlockingLevel::Strict => {
                            if engine.compiling_strict_fp.as_deref() == Some(fp.as_str()) {
                                let was_fallback = engine.strict_chunks.is_empty();
                                engine.strict_chunks = compiled;
                                engine.strict_chunks_fp = fp.clone();
                                engine.compiling_strict_fp = None;
                                engine.generation = engine.generation.wrapping_add(1);
                                return Some(was_fallback);
                            }
                        }
                        BlockingLevel::Off => {}
                    }
                    None
                });
                if let Some(was_fallback) = installed {
                    ON_CHUNKS_READY.with(|cb_slot| {
                        if let Some(cb) = cb_slot.borrow().as_ref() {
                            cb(was_fallback);
                        }
                    });
                }
            }
            return;
        };

        let store_next = store.clone();
        let chunk_id = chunk.identifier.clone();
        store.save_async(&chunk.identifier, &chunk.json, move |res| {
            if let Ok(filter) = res {
                compiled.push(filter);
                saved_ids.push(chunk_id);
            }
            save_chunks_sequentially(
                store_next, store_dir, level, fp, pending, compiled, saved_ids,
            );
        });
    }

    fn schedule_async_chunks_compile(
        store_dir: PathBuf,
        lists_dir: PathBuf,
        enabled_lists: Vec<String>,
        custom_rules: String,
        level: BlockingLevel,
        fp: String,
    ) {
        std::thread::spawn(move || {
            let chunks = crate::adblock_engine::build_webkit_content_blocker_chunks(
                Some(&lists_dir),
                &enabled_lists,
                &custom_rules,
                level,
                &fp,
            );
            glib::idle_add_once(move || {
                let store_opt = ENGINE.with(|slot| slot.borrow().as_ref().map(|e| e.store.clone()));
                let Some(store) = store_opt else {
                    return;
                };
                let queue = std::collections::VecDeque::from(chunks);
                save_chunks_sequentially(
                    store,
                    store_dir,
                    level,
                    fp,
                    queue,
                    Vec::new(),
                    Vec::new(),
                );
            });
        });
    }

    fn host_allow_patterns(url: &str) -> Vec<String> {
        let Ok(parsed) = Url::parse(url) else {
            return Vec::new();
        };
        let Some(raw_host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
            return Vec::new();
        };
        let base = raw_host.strip_prefix("www.").unwrap_or(&raw_host);
        let mut out = vec![
            format!("https://{raw_host}/*"),
            format!("http://{raw_host}/*"),
        ];
        if base != raw_host {
            out.push(format!("https://{base}/*"));
            out.push(format!("http://{base}/*"));
        }
        out.push(format!("https://*.{base}/*"));
        out.push(format!("http://*.{base}/*"));
        out
    }

    impl CompiledShieldsEngine {
        pub fn build(
            store_dir: &Path,
            lists_dir: &Path,
            enabled_lists: &[String],
            custom_rules: &str,
        ) -> Result<Self, String> {
            let store = ContentFilterStore::new(store_dir)?;
            let standard_fallback =
                store.load_or_save_sync(FILTER_ID_STANDARD, &standard_filter_json())?;

            let compiled_custom = compile_custom_rules_json(custom_rules);
            let custom = if compiled_custom.rule_count > 0 {
                store
                    .save_sync(FILTER_ID_CUSTOM, &compiled_custom.json)
                    .ok()
            } else {
                None
            };

            let isolated_script = UserScript::for_world(
                LINUX_SHIELDS_ISOLATED_JS,
                UserContentInjectedFrames::AllFrames,
                UserScriptInjectionTime::Start,
                crate::NIMBLE_INTERNAL_WORLD,
                &["https://*/*", "http://*/*"],
                &[],
            );
            let youtube_main_script = UserScript::new(
                YOUTUBE_ADBLOCK_MAIN_WORLD_JS,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &["https://youtube.com/*", "https://*.youtube.com/*"],
                &[],
            );
            let selection_style = UserStyleSheet::new(
                TEXT_SELECTION_HIGHLIGHT_CSS,
                UserContentInjectedFrames::AllFrames,
                UserStyleLevel::User,
                &["https://*/*", "http://*/*"],
                &[],
            );

            let fp = crate::adblock_engine::current_runtime()
                .map(|r| r.fingerprint.clone())
                .unwrap_or_default();
            let (standard_chunks, standard_chunks_fp, compiling_standard_fp) = if !fp.is_empty() {
                if let Some(cached) = try_load_cached_chunks(&store, store_dir, "std", &fp) {
                    (cached, fp.clone(), None)
                } else {
                    schedule_async_chunks_compile(
                        store_dir.to_path_buf(),
                        lists_dir.to_path_buf(),
                        enabled_lists.to_vec(),
                        custom_rules.to_string(),
                        BlockingLevel::Standard,
                        fp.clone(),
                    );
                    if let Some((prev_fp, prev_chunks)) =
                        try_load_newest_cached_chunks(&store, store_dir, "std")
                    {
                        (prev_chunks, prev_fp, Some(fp))
                    } else {
                        (Vec::new(), String::new(), Some(fp))
                    }
                }
            } else if let Some((prev_fp, prev_chunks)) =
                try_load_newest_cached_chunks(&store, store_dir, "std")
            {
                (prev_chunks, prev_fp, None)
            } else {
                (Vec::new(), String::new(), None)
            };

            Ok(Self {
                store_dir: store_dir.to_path_buf(),
                lists_dir: lists_dir.to_path_buf(),
                store,
                standard_fallback,
                standard_chunks,
                standard_chunks_fp,
                compiling_standard_fp,
                strict_fallback: None,
                strict_chunks: Vec::new(),
                strict_chunks_fp: String::new(),
                compiling_strict_fp: None,
                https_upgrade: None,
                block_scripts: None,
                block_3p_cookies: None,
                custom,
                custom_domains: compiled_custom.blocked_domains,
                custom_source: custom_rules.to_string(),
                enabled_lists: enabled_lists.to_vec(),
                generation: 1,
                isolated_script,
                youtube_main_script,
                selection_style,
            })
        }

        fn needs_optional_filters(&self, config: &SiteShieldsConfig) -> bool {
            if !config.enabled {
                return false;
            }
            let rt_fp = crate::adblock_engine::current_runtime()
                .map(|r| r.fingerprint.clone())
                .unwrap_or_default();
            let needs_std_chunks = !rt_fp.is_empty()
                && config.level != BlockingLevel::Off
                && self.standard_chunks_fp != rt_fp
                && self.compiling_standard_fp.as_deref() != Some(rt_fp.as_str());
            let needs_strict_chunks = !rt_fp.is_empty()
                && config.level == BlockingLevel::Strict
                && self.strict_chunks_fp != rt_fp
                && self.compiling_strict_fp.as_deref() != Some(rt_fp.as_str());

            needs_std_chunks
                || needs_strict_chunks
                || (config.level == BlockingLevel::Strict && self.strict_fallback.is_none())
                || (config.https_upgrade && self.https_upgrade.is_none())
                || (config.block_scripts && self.block_scripts.is_none())
                || (config.block_third_party_cookies && self.block_3p_cookies.is_none())
        }

        fn ensure_optional_filters(&mut self, config: &SiteShieldsConfig) {
            if !config.enabled {
                return;
            }
            let rt_fp = crate::adblock_engine::current_runtime()
                .map(|r| r.fingerprint.clone())
                .unwrap_or_default();
            if !rt_fp.is_empty()
                && config.level != BlockingLevel::Off
                && self.standard_chunks_fp != rt_fp
                && self.compiling_standard_fp.as_deref() != Some(rt_fp.as_str())
            {
                if let Some(cached) =
                    try_load_cached_chunks(&self.store, &self.store_dir, "std", &rt_fp)
                {
                    self.standard_chunks = cached;
                    self.standard_chunks_fp = rt_fp.clone();
                    self.generation = self.generation.wrapping_add(1);
                } else {
                    self.compiling_standard_fp = Some(rt_fp.clone());
                    schedule_async_chunks_compile(
                        self.store_dir.clone(),
                        self.lists_dir.clone(),
                        self.enabled_lists.clone(),
                        self.custom_source.clone(),
                        BlockingLevel::Standard,
                        rt_fp.clone(),
                    );
                }
            }
            if config.level == BlockingLevel::Strict {
                if self.strict_fallback.is_none() {
                    self.strict_fallback = self
                        .store
                        .load_or_save_sync(FILTER_ID_STRICT, &strict_filter_json())
                        .ok();
                }
                if !rt_fp.is_empty()
                    && self.strict_chunks_fp != rt_fp
                    && self.compiling_strict_fp.as_deref() != Some(rt_fp.as_str())
                {
                    if let Some(cached) =
                        try_load_cached_chunks(&self.store, &self.store_dir, "strict", &rt_fp)
                    {
                        self.strict_chunks = cached;
                        self.strict_chunks_fp = rt_fp.clone();
                        self.generation = self.generation.wrapping_add(1);
                    } else {
                        self.compiling_strict_fp = Some(rt_fp.clone());
                        schedule_async_chunks_compile(
                            self.store_dir.clone(),
                            self.lists_dir.clone(),
                            self.enabled_lists.clone(),
                            self.custom_source.clone(),
                            BlockingLevel::Strict,
                            rt_fp,
                        );
                    }
                }
            }
            if config.https_upgrade && self.https_upgrade.is_none() {
                self.https_upgrade = self
                    .store
                    .load_or_save_sync(FILTER_ID_HTTPS, &https_upgrade_filter_json())
                    .ok();
            }
            if config.block_scripts && self.block_scripts.is_none() {
                self.block_scripts = self
                    .store
                    .load_or_save_sync(FILTER_ID_SCRIPTS, &block_scripts_filter_json())
                    .ok();
            }
            if config.block_third_party_cookies && self.block_3p_cookies.is_none() {
                self.block_3p_cookies = self
                    .store
                    .load_or_save_sync(FILTER_ID_3P_COOKIES, &block_3p_cookies_filter_json())
                    .ok();
            }
        }

        pub fn update_rules_and_lists(
            &mut self,
            enabled_lists: &[String],
            custom_rules: &str,
        ) -> Result<usize, String> {
            let compiled = compile_custom_rules_json(custom_rules);
            self.custom_source = custom_rules.to_string();
            self.enabled_lists = enabled_lists.to_vec();
            self.custom_domains = compiled.blocked_domains;
            if compiled.rule_count > 0 {
                self.custom = self.store.save_sync(FILTER_ID_CUSTOM, &compiled.json).ok();
            } else {
                self.custom = None;
            }
            self.generation = self.generation.wrapping_add(1);
            if let Some(rt) = crate::adblock_engine::current_runtime() {
                let fp = rt.fingerprint.clone();
                if self.standard_chunks_fp != fp {
                    if let Some(cached) =
                        try_load_cached_chunks(&self.store, &self.store_dir, "std", &fp)
                    {
                        self.standard_chunks = cached;
                        self.standard_chunks_fp = fp.clone();
                        self.compiling_standard_fp = None;
                    } else {
                        self.compiling_standard_fp = Some(fp.clone());
                        schedule_async_chunks_compile(
                            self.store_dir.clone(),
                            self.lists_dir.clone(),
                            self.enabled_lists.clone(),
                            self.custom_source.clone(),
                            BlockingLevel::Standard,
                            fp,
                        );
                    }
                }
            }
            Ok(crate::adblock_engine::normalize_custom_rules_for_adblock(custom_rules).1)
        }

        pub fn apply_to_manager(
            &self,
            manager: &UserContentManager,
            config: &SiteShieldsConfig,
            url: &str,
        ) -> bool {
            use glib::object::ObjectType;
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};

            type AppliedShieldsEntry = (SiteShieldsConfig, u64, u64);

            thread_local! {
                static APPLIED_STATE: RefCell<HashMap<usize, AppliedShieldsEntry>> =
                    RefCell::new(HashMap::new());
            }

            let mut filter_hasher = DefaultHasher::new();
            self.custom_source.hash(&mut filter_hasher);
            self.enabled_lists.hash(&mut filter_hasher);
            self.generation.hash(&mut filter_hasher);
            self.standard_chunks_fp.hash(&mut filter_hasher);
            self.strict_chunks_fp.hash(&mut filter_hasher);
            let filter_hash = filter_hasher.finish();

            let url_host_key = host_from_url(url).unwrap_or_default();
            let mut full_hasher = DefaultHasher::new();
            filter_hash.hash(&mut full_hasher);
            url_host_key.hash(&mut full_hasher);
            let full_hash = full_hasher.finish();
            let ptr = manager.as_ptr() as usize;

            let (already_synced, filters_changed) = APPLIED_STATE.with(|map| {
                if let Some((prev_cfg, prev_filter_hash, prev_full_hash)) = map.borrow().get(&ptr) {
                    if prev_cfg == config && *prev_full_hash == full_hash {
                        return (true, false);
                    }
                    let same_filters = prev_cfg == config && *prev_filter_hash == filter_hash;
                    (false, !same_filters)
                } else {
                    (false, true)
                }
            });
            if already_synced {
                return false;
            }

            if filters_changed {
                manager.remove_all_filters();
            }
            manager.remove_all_scripts();
            manager.remove_all_style_sheets();
            manager.add_style_sheet(&self.selection_style);

            APPLIED_STATE.with(|map| {
                let mut m = map.borrow_mut();
                if m.len() > 256 {
                    m.clear();
                }
                m.insert(ptr, (config.clone(), filter_hash, full_hash));
            });

            if !config.enabled {
                return true;
            }

            match config.level {
                BlockingLevel::Off => {
                    if filters_changed && let Some(ref custom) = self.custom {
                        add_filter_to_manager(manager, custom);
                    }
                }
                BlockingLevel::Standard => {
                    if filters_changed {
                        if !self.standard_chunks.is_empty() {
                            for chunk in &self.standard_chunks {
                                add_filter_to_manager(manager, chunk);
                            }
                        } else {
                            add_filter_to_manager(manager, &self.standard_fallback);
                            if let Some(ref custom) = self.custom {
                                add_filter_to_manager(manager, custom);
                            }
                        }
                    }
                    manager.add_script(&self.isolated_script);
                    manager.add_script(&self.youtube_main_script);
                }
                BlockingLevel::Strict => {
                    if filters_changed {
                        if !self.strict_chunks.is_empty() {
                            for chunk in &self.strict_chunks {
                                add_filter_to_manager(manager, chunk);
                            }
                        } else if !self.standard_chunks.is_empty() {
                            for chunk in &self.standard_chunks {
                                add_filter_to_manager(manager, chunk);
                            }
                            if let Some(ref strict) = self.strict_fallback {
                                add_filter_to_manager(manager, strict);
                            }
                        } else {
                            add_filter_to_manager(manager, &self.standard_fallback);
                            if let Some(ref strict) = self.strict_fallback {
                                add_filter_to_manager(manager, strict);
                            }
                            if let Some(ref custom) = self.custom {
                                add_filter_to_manager(manager, custom);
                            }
                        }
                    }
                    manager.add_script(&self.isolated_script);
                    manager.add_script(&self.youtube_main_script);
                }
            }

            // Pass 1 & Pass 2 Brave `adblock-rust` cosmetic CSS, procedural rules & scriptlets.
            if config.level != BlockingLevel::Off
                && !url.is_empty()
                && !is_captcha_or_challenge_url(url)
                && let Some(runtime) = crate::adblock_engine::current_runtime()
            {
                let allow_owned = host_allow_patterns(url);
                let allow_refs: Vec<&str> = allow_owned.iter().map(String::as_str).collect();
                if !allow_refs.is_empty() {
                    let plan = runtime.plan_cosmetic_for_url(url, config.level);
                    let css = build_cosmetic_css_from_plan(&plan);
                    if !css.is_empty() {
                        let sheet = UserStyleSheet::new(
                            &css,
                            UserContentInjectedFrames::AllFrames,
                            UserStyleLevel::User,
                            &allow_refs,
                            &[],
                        );
                        manager.add_style_sheet(&sheet);
                    }
                    if !plan.injected_script.is_empty() {
                        let wrapped = format!(
                            "(function(){{try{{\n{}\n}}catch(_){{}}}})();",
                            plan.injected_script
                        );
                        let scriptlet = UserScript::new(
                            &wrapped,
                            UserContentInjectedFrames::AllFrames,
                            UserScriptInjectionTime::Start,
                            &allow_refs,
                            &[],
                        );
                        manager.add_script(&scriptlet);
                    }
                    let runner_js = build_cosmetic_runner_js(&plan, config.level, false);
                    if !runner_js.is_empty() {
                        let runner_script = UserScript::for_world(
                            &runner_js,
                            UserContentInjectedFrames::AllFrames,
                            UserScriptInjectionTime::Start,
                            crate::NIMBLE_INTERNAL_WORLD,
                            &allow_refs,
                            &[],
                        );
                        manager.add_script(&runner_script);
                    }
                }
            }

            if filters_changed {
                if config.https_upgrade
                    && let Some(ref https_upgrade) = self.https_upgrade
                {
                    add_filter_to_manager(manager, https_upgrade);
                }
                if config.block_scripts
                    && let Some(ref block_scripts) = self.block_scripts
                {
                    add_filter_to_manager(manager, block_scripts);
                }
                if config.block_third_party_cookies
                    && let Some(ref block_3p_cookies) = self.block_3p_cookies
                {
                    add_filter_to_manager(manager, block_3p_cookies);
                }
            }
            true
        }
    }

    thread_local! {
        static ENGINE_BUSY: Cell<bool> = const { Cell::new(false) };
    }

    pub fn ensure_engine(
        store_dir: &Path,
        lists_dir: &Path,
        enabled_lists: &[String],
        custom_rules: &str,
    ) -> Result<(), String> {
        enum Action {
            Ready,
            UpdateRules,
            Build,
        }

        let action = ENGINE.with(|slot| {
            let borrow = slot.borrow();
            match borrow.as_ref() {
                Some(engine) if engine.store_dir == store_dir => {
                    if engine.custom_source != custom_rules || engine.enabled_lists != enabled_lists
                    {
                        Action::UpdateRules
                    } else {
                        Action::Ready
                    }
                }
                _ => Action::Build,
            }
        });

        match action {
            Action::Ready => Ok(()),
            Action::UpdateRules => {
                if ENGINE_BUSY.with(|busy| busy.replace(true)) {
                    return Err("shields engine busy".to_string());
                }
                let taken = ENGINE.with(|slot| slot.borrow_mut().take());
                let res = if let Some(mut engine) = taken {
                    let update_res = engine.update_rules_and_lists(enabled_lists, custom_rules);
                    ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
                    update_res.map(|_| ())
                } else {
                    Ok(())
                };
                ENGINE_BUSY.with(|busy| busy.set(false));
                res
            }
            Action::Build => {
                if ENGINE_BUSY.with(|busy| busy.replace(true)) {
                    return Err("shields engine busy".to_string());
                }
                let built =
                    CompiledShieldsEngine::build(store_dir, lists_dir, enabled_lists, custom_rules);
                ENGINE_BUSY.with(|busy| busy.set(false));
                let engine = built?;
                ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
                Ok(())
            }
        }
    }

    pub fn apply_site_config_to_manager(
        store_dir: &Path,
        lists_dir: &Path,
        enabled_lists: &[String],
        custom_rules: &str,
        manager: &UserContentManager,
        config: &SiteShieldsConfig,
        url: &str,
    ) -> bool {
        if ensure_engine(store_dir, lists_dir, enabled_lists, custom_rules).is_err() {
            return false;
        }
        let needs_lazy = ENGINE.with(|slot| {
            slot.borrow()
                .as_ref()
                .is_some_and(|engine| engine.needs_optional_filters(config))
        });
        if needs_lazy && !ENGINE_BUSY.with(|busy| busy.replace(true)) {
            let taken = ENGINE.with(|slot| slot.borrow_mut().take());
            if let Some(mut engine) = taken {
                engine.ensure_optional_filters(config);
                ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
            }
            ENGINE_BUSY.with(|busy| busy.set(false));
        }
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow().as_ref() {
                engine.apply_to_manager(manager, config, url)
            } else {
                false
            }
        })
    }

    pub fn update_rules_in_engine(
        store_dir: &Path,
        lists_dir: &Path,
        enabled_lists: &[String],
        custom_rules: &str,
    ) -> Result<usize, String> {
        ensure_engine(store_dir, lists_dir, enabled_lists, custom_rules)?;
        if ENGINE_BUSY.with(|busy| busy.replace(true)) {
            return Err("shields engine busy".to_string());
        }
        let taken = ENGINE.with(|slot| slot.borrow_mut().take());
        let res = if let Some(mut engine) = taken {
            let update_res = engine.update_rules_and_lists(enabled_lists, custom_rules);
            ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
            update_res
        } else {
            Ok(0)
        };
        ENGINE_BUSY.with(|busy| busy.set(false));
        res
    }

    /// Forces async recompilation of WebKit content filter chunks after a filter list update.
    pub fn invalidate_and_recompile(
        store_dir: &Path,
        lists_dir: &Path,
        enabled_lists: &[String],
        custom_rules: &str,
    ) {
        let _ = update_rules_in_engine(store_dir, lists_dir, enabled_lists, custom_rules);
    }

    /// Native content filters enforce blocking. Only failed subresources need
    /// attribution for the counter. Running the Rust matcher at load start
    /// stalls GTK during bursts of successful image, script and media requests.
    pub fn observe_failed_subresources(
        view: &webkit2gtk::WebView,
        on_failure: impl Fn(&str, &str) + 'static,
    ) {
        use webkit2gtk::{WebResourceExt, WebViewExt};

        let on_failure = Rc::new(on_failure);
        view.connect_resource_load_started(move |view, resource, _| {
            // Keep the initiating document even if the tab navigates before failure.
            let Some(top_uri) = view.uri() else { return };
            let on_failure = Rc::clone(&on_failure);
            resource.connect_failed(move |res, _| {
                let Some(uri) = res.uri() else { return };
                if uri != top_uri && (uri.starts_with("https://") || uri.starts_with("http://")) {
                    on_failure(&top_uri, &uri);
                }
            });
        });
    }

    pub fn match_blocked_resource(resource_url: &str, level: BlockingLevel) -> Option<String> {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow().as_ref() {
                matched_blocked_domain(resource_url, level, &engine.custom_domains)
            } else {
                matched_blocked_domain(resource_url, level, &HashSet::new())
            }
        })
    }

    pub fn evaluate_popup_request(
        target_url: &str,
        opener_url: Option<&str>,
        is_link_click: bool,
        is_user_gesture: bool,
        config: &SiteShieldsConfig,
    ) -> Option<String> {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow().as_ref() {
                should_block_popup_request(
                    target_url,
                    opener_url,
                    is_link_click,
                    is_user_gesture,
                    config,
                    &engine.custom_domains,
                )
            } else {
                should_block_popup_request(
                    target_url,
                    opener_url,
                    is_link_click,
                    is_user_gesture,
                    config,
                    &HashSet::new(),
                )
            }
        })
    }

    pub fn evaluate_child_popup_navigation(
        target_url: &str,
        opener_url: Option<&str>,
        is_link_click: bool,
        config: &SiteShieldsConfig,
    ) -> Option<String> {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow().as_ref() {
                should_block_child_popup_navigation(
                    target_url,
                    opener_url,
                    is_link_click,
                    config,
                    &engine.custom_domains,
                )
            } else {
                should_block_child_popup_navigation(
                    target_url,
                    opener_url,
                    is_link_click,
                    config,
                    &HashSet::new(),
                )
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nimble-shields-test-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn normalizes_hosts_and_persists_per_site_overrides() {
        let dir = temp_dir("store");
        let path = dir.join("shields.json");
        let mut store = ShieldsStore::default();
        assert_eq!(
            host_from_url("https://www.YouTube.com/watch?v=1").as_deref(),
            Some("youtube.com")
        );
        assert!(host_from_url("about:blank").is_none());

        store.update_site(
            "www.youtube.com",
            SiteShieldsPatch {
                level: Some(BlockingLevel::Strict),
                https_upgrade: Some(true),
                ..Default::default()
            },
        );
        store.save_to_path(&path).expect("save shields");

        let reloaded = ShieldsStore::load_from_path(&path);
        let yt = reloaded.effective_for_host(Some("youtube.com"));
        assert_eq!(yt.level, BlockingLevel::Strict);
        assert!(yt.https_upgrade);
        let gh = reloaded.effective_for_host(Some("github.com"));
        assert_eq!(gh.level, BlockingLevel::Standard);
        assert!(!gh.https_upgrade);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_custom_easylist_and_domain_rules_into_valid_webkit_json() {
        let raw = "\
! Comment line
# Another comment
||ads.example.com^
||tracker.test.org^$third-party,script
plain-tracker.net
##.annoying-banner
youtube.com##.promo-slot
@@||allowed-partner.com^
";
        let compiled = compile_custom_rules_json(raw);
        assert_eq!(compiled.rule_count, 6);
        assert!(compiled.blocked_domains.contains("ads.example.com"));
        assert!(compiled.blocked_domains.contains("tracker.test.org"));
        assert!(compiled.blocked_domains.contains("plain-tracker.net"));
        let parsed: serde_json::Value = serde_json::from_slice(&compiled.json).expect("valid json");
        assert_eq!(parsed.as_array().unwrap().len(), 6);
    }

    #[test]
    fn matches_standard_strict_and_custom_blocked_domains() {
        let mut custom = HashSet::new();
        custom.insert("my-custom-ad.example".to_string());

        assert_eq!(
            matched_blocked_domain(
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("googlesyndication.com")
        );
        assert_eq!(
            matched_blocked_domain(
                "https://ct.pinterest.com/v3/?event=pagevisit",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("ct.pinterest.com")
        );
        assert_eq!(
            matched_blocked_domain(
                "https://www.youtube.com/pagead/viewthroughconversion",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("youtube.com")
        );
        assert_eq!(
            matched_blocked_domain(
                "https://sub.my-custom-ad.example/banner.js",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("my-custom-ad.example")
        );
        assert!(
            matched_blocked_domain(
                "https://github.com/ItzEvhyx/Nimble-browser",
                BlockingLevel::Strict,
                &custom
            )
            .is_none()
        );
        assert!(
            matched_blocked_domain("https://doubleclick.net/ad", BlockingLevel::Off, &custom)
                .is_none()
        );
        assert_eq!(
            matched_blocked_domain(
                "https://acscdn.com/script/aclib.js",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("acscdn.com")
        );
        assert_eq!(
            matched_blocked_domain(
                "https://usrpubtrck.com/ut/hb.php?v=1",
                BlockingLevel::Standard,
                &custom
            )
            .as_deref(),
            Some("usrpubtrck.com")
        );
    }

    #[test]
    fn blocks_popunders_and_affiliate_redirects_while_preserving_oauth_and_legit_links() {
        let custom = HashSet::new();
        let std_cfg = SiteShieldsConfig::default();
        let strict_cfg = SiteShieldsConfig {
            level: BlockingLevel::Strict,
            ..SiteShieldsConfig::default()
        };
        let off_cfg = SiteShieldsConfig {
            enabled: false,
            ..SiteShieldsConfig::default()
        };

        // Adcash / affiliate / Shopee popunder from anipm.pk -> BLOCKED
        assert!(
            should_block_popup_request(
                "https://acscdn.com/script/suv5.js",
                Some("https://anipm.pk/watch/123"),
                false,
                true,
                &std_cfg,
                &custom,
            )
            .is_some()
        );
        assert!(
            should_block_popup_request(
                "https://random-rotator.xyz/afu.php?zoneid=12291522",
                Some("https://anipm.pk/watch/123"),
                false,
                true,
                &std_cfg,
                &custom,
            )
            .is_some()
        );
        assert!(
            should_block_popup_request(
                "https://s.shopee.ph/abc123",
                Some("https://anipm.pk/watch/123"),
                false,
                true,
                &std_cfg,
                &custom,
            )
            .is_some()
        );
        assert!(
            should_block_child_popup_navigation(
                "https://shopee.ph/buyer/login?next=https://shopee.ph/promo",
                Some("https://anipm.pk/watch/123"),
                false,
                &std_cfg,
                &custom,
            )
            .is_some()
        );
        // Unsolicited non-user-gesture cross-origin popup -> BLOCKED
        assert!(
            should_block_popup_request(
                "https://unknown-promo.example/landing",
                Some("https://anipm.pk/"),
                false,
                false,
                &std_cfg,
                &custom,
            )
            .is_some()
        );

        // Async OAuth popup (even without live user gesture) -> ALLOWED
        assert!(
            should_block_popup_request(
                "https://accounts.google.com/o/oauth2/v2/auth?client_id=123&redirect_uri=https://anipm.pk/cb",
                Some("https://anipm.pk/"),
                false,
                false,
                &strict_cfg,
                &custom,
            )
            .is_none()
        );
        assert!(
            should_block_popup_request(
                "https://www.facebook.com/v18.0/dialog/oauth?client_id=999",
                Some("https://pinterest.com/"),
                false,
                false,
                &strict_cfg,
                &custom,
            )
            .is_none()
        );

        // Legitimate user link click from Google to Shopee -> ALLOWED
        assert!(
            should_block_popup_request(
                "https://shopee.ph/search?keyword=keyboard",
                Some("https://www.google.com/search?q=shopee"),
                true,
                true,
                &std_cfg,
                &custom,
            )
            .is_none()
        );
        assert!(
            should_block_child_popup_navigation(
                "https://shopee.ph/search?keyword=keyboard",
                Some("https://www.google.com/search?q=shopee"),
                true,
                &std_cfg,
                &custom,
            )
            .is_none()
        );

        // Shields DOWN -> popups allowed
        assert!(
            should_block_popup_request(
                "https://s.shopee.ph/abc123",
                Some("https://anipm.pk/"),
                false,
                true,
                &off_cfg,
                &custom,
            )
            .is_none()
        );

        // Meeting platforms brand siblings & trusted openers remain unblocked.
        assert!(is_same_site_or_brand_sibling(
            "teams.public.onecdn.static.microsoft",
            "teams.microsoft.com"
        ));
        assert!(is_same_site_or_brand_sibling(
            "statics.teams.cdn.office.net",
            "teams.live.com"
        ));
        assert!(is_same_site_or_brand_sibling("st1.zoom.us", "app.zoom.us"));
        assert!(
            should_block_popup_request(
                "https://teams.microsoft.com/v2/?meeting=1",
                Some("https://teams.microsoft.com/v2/"),
                true,
                true,
                &std_cfg,
                &custom,
            )
            .is_none()
        );
    }

    #[test]
    fn youtube_shields_scriptlet_and_rules_preserve_innertube_and_playback() {
        let custom = HashSet::new();
        assert_eq!(FILTER_ID_STANDARD, "nimble-shields-standard-v4");
        // log_event must not be blocked (causes Polymer / anti-adblock instability).
        assert!(
            matched_blocked_domain(
                "https://www.youtube.com/youtubei/v1/log_event?alt=json",
                BlockingLevel::Standard,
                &custom,
            )
            .is_none()
        );
        let std_json = String::from_utf8(standard_filter_json()).expect("utf8 filter json");
        assert!(!std_json.contains("youtubei/v1/log_event"));

        // Scriptlet must only touch /youtubei/v1/player, never /youtubei/v1/next (comments/SPA nav).
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("/youtubei/v1/player"));
        assert!(!COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("/youtubei/v1/next"));
        // Patched responses must strip compressed encoding/length headers and preserve res.url.
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("headers.delete('content-encoding')"));
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("headers.delete('content-length')"));
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("Object.defineProperty(patched, 'url'"));
        // Must NOT attach a subtree class MutationObserver to document.body (freezes/loops YouTube).
        assert!(
            !COSMETIC_AND_VIDEO_ADBLOCK_JS
                .contains("observer.observe(document.body, { attributes: true, subtree: true")
        );
        // Must restore video.muted after an ad finishes.
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("mutedVideo.muted = savedMuted"));
    }

    #[test]
    fn webkit_standard_filter_exempts_first_party_meta_domains() {
        let rules: Vec<serde_json::Value> =
            serde_json::from_slice(&standard_filter_json()).expect("valid webkit filter json");
        for target in ["connect\\.facebook\\.net", "graph\\.instagram\\.com"] {
            let rule = rules
                .iter()
                .find(|r| {
                    r.get("trigger")
                        .and_then(|t| t.get("url-filter"))
                        .and_then(|u| u.as_str())
                        .is_some_and(|u| u.contains(target))
                })
                .unwrap_or_else(|| panic!("expected rule for {target}"));
            let unless = rule["trigger"]["unless-domain"]
                .as_array()
                .expect("unless-domain array");
            let domains: Vec<&str> = unless.iter().filter_map(|v| v.as_str()).collect();
            assert!(domains.contains(&"*facebook.com"));
            assert!(domains.contains(&"*fbsbx.com"));
            assert!(domains.contains(&"*messenger.com"));
            assert!(domains.contains(&"*instagram.com"));
        }
        assert!(is_same_site_or_brand_sibling(
            "cdn.fbsbx.com",
            "www.facebook.com"
        ));
        assert!(is_same_site_or_brand_sibling(
            "cdn.fbsbx.com",
            "www.messenger.com"
        ));
        assert!(
            matched_blocked_domain_for_page(
                "https://cdn.fbsbx.com/v/t59.2708-21/video.mp4",
                Some("www.messenger.com"),
                BlockingLevel::Strict,
                &HashSet::new(),
            )
            .is_none()
        );
    }

    #[test]
    fn captcha_challenge_origins_are_exempted_from_blocking_popups_and_3p_cookie_rules() {
        let mut custom = HashSet::new();
        custom.insert("challenges.cloudflare.com".to_string());
        let strict_cfg = SiteShieldsConfig {
            level: BlockingLevel::Strict,
            ..SiteShieldsConfig::default()
        };

        for url in [
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/h/b/turnstile/if/ov2/av0/rcv0/",
            "https://example.com/cdn-cgi/challenge-platform/h/g/orchestrate/chl_page/v1",
            "https://www.google.com/recaptcha/api2/anchor?k=abc",
            "https://www.recaptcha.net/recaptcha/api2/bframe?k=abc",
            "https://newassets.hcaptcha.com/captcha/v1/static/hcaptcha.html",
            "https://client-api.arkoselabs.com/fc/gc/",
            "https://geo.captcha-delivery.com/captcha/",
            "https://0123.edge.sdk.awswaf.com/challenge",
        ] {
            assert!(
                is_captcha_or_challenge_url(url),
                "expected CAPTCHA recognition for {url}"
            );
            assert!(
                is_oauth_or_identity_url(url),
                "expected popup/redirect exemption for {url}"
            );
            assert!(
                matched_blocked_domain_for_page(
                    url,
                    Some("example.com"),
                    BlockingLevel::Strict,
                    &custom
                )
                .is_none(),
                "CAPTCHA URL must never be blocked: {url}"
            );
            assert!(
                should_block_popup_request(
                    url,
                    Some("https://example.com/"),
                    false,
                    false,
                    &strict_cfg,
                    &custom,
                )
                .is_none(),
                "CAPTCHA popup must never be blocked: {url}"
            );
        }

        assert!(!is_captcha_or_challenge_url("https://example.com/login"));
        assert!(!is_captcha_or_challenge_url(
            "https://www.google.com/search?q=captcha"
        ));

        let cookie_rules: Vec<serde_json::Value> =
            serde_json::from_slice(&block_3p_cookies_filter_json())
                .expect("valid 3p cookie filter json");
        assert!(cookie_rules.len() > 2);
        assert_eq!(cookie_rules[0]["action"]["type"], "block-cookies");
        assert!(cookie_rules.iter().skip(1).any(|r| {
            r["action"]["type"] == "ignore-previous-rules"
                && r["trigger"]["url-filter"]
                    .as_str()
                    .is_some_and(|u| u.contains("challenges\\.cloudflare\\.com"))
        }));
        assert!(cookie_rules.iter().skip(1).any(|r| {
            r["action"]["type"] == "ignore-previous-rules"
                && r["trigger"]["url-filter"]
                    .as_str()
                    .is_some_and(|u| u.contains("hcaptcha\\.com"))
        }));
        assert!(cookie_rules.iter().skip(1).any(|r| {
            r["action"]["type"] == "ignore-previous-rules"
                && r["trigger"]["url-filter"]
                    .as_str()
                    .is_some_and(|u| u.contains("google\\.com/recaptcha/"))
        }));

        // Both isolated Linux scriptlet and Windows scriptlet must guard CAPTCHA pages.
        assert!(LINUX_SHIELDS_ISOLATED_JS.contains("challenges\\.cloudflare\\.com"));
        assert!(LINUX_SHIELDS_ISOLATED_JS.contains("pageHasCaptchaChallenge"));
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("challenges\\.cloudflare\\.com"));
        assert!(COSMETIC_AND_VIDEO_ADBLOCK_JS.contains("if (!isTopFrame) return;"));
    }

    #[cfg(unix)]
    #[test]
    fn save_to_path_creates_private_file_and_ignores_stale_tmp_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = temp_dir("priv");
        let sentinel = dir.join("outside-sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::set_permissions(&sentinel, fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("shields.json");
        let stale_tmp = path.with_extension("json.tmp");
        symlink(&sentinel, &stale_tmp).unwrap();

        let mut store = ShieldsStore::default();
        store.update_site(
            "example.org",
            SiteShieldsPatch {
                level: Some(BlockingLevel::Strict),
                ..Default::default()
            },
        );
        store.save_to_path(&path).expect("save private shields");

        let mode = fs::symlink_metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");
        assert_eq!(
            fs::symlink_metadata(&sentinel)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        let reloaded = ShieldsStore::load_from_path(&path);
        assert_eq!(
            reloaded.effective_for_host(Some("example.org")).level,
            BlockingLevel::Strict
        );

        let symlink_dest = dir.join("symlink-shields.json");
        symlink(&sentinel, &symlink_dest).unwrap();
        assert!(store.save_to_path(&symlink_dest).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");

        let _ = fs::remove_dir_all(&dir);
    }
}
