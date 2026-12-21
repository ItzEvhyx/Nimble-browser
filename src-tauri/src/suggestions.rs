use std::collections::HashMap;

use serde::Serialize;
use url::Url;

use crate::history::HistoryEntry;
use crate::navigation::{ResolvedInput, SearchProvider, parse_address_bar_input};
use crate::pinned_projects::PinnedProject;
use crate::quick_sites::QuickSiteStore;
use crate::security::is_allowed_content_navigation;

pub const MAX_DESTINATION_SUGGESTIONS: usize = 6;
const MAX_FAVICON_LEN: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddressSuggestionKind {
    OpenTab,
    History,
    QuickSite,
    PinnedProject,
    Search,
}

impl AddressSuggestionKind {
    fn source_priority(self) -> u8 {
        match self {
            Self::OpenTab => 0,
            Self::History => 1,
            Self::QuickSite => 2,
            Self::PinnedProject => 3,
            Self::Search => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressSuggestionItem {
    pub id: String,
    pub kind: AddressSuggestionKind,
    pub title: String,
    pub url: Option<String>,
    pub display_url: String,
    pub favicon_data_url: Option<String>,
    pub tab_id: Option<u64>,
    pub search_query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressSuggestionsResponse {
    pub generation: u64,
    pub tab_id: u64,
    pub workspace_id: Option<String>,
    pub items: Vec<AddressSuggestionItem>,
}

#[derive(Debug, Clone)]
pub struct SuggestionTabCandidate {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub favicon_data_url: Option<String>,
    pub last_active_ms: u64,
}

#[derive(Debug, Clone)]
struct RankedCandidate<'a> {
    id: String,
    kind: AddressSuggestionKind,
    title: String,
    url: String,
    display_url: String,
    favicon_data_url: Option<&'a str>,
    tab_id: Option<u64>,
    match_tier: u8,
    recency_ms: u64,
}

fn sanitize_cached_favicon(raw: Option<&str>) -> Option<&str> {
    let value = raw?.trim();
    if value.len() > MAX_FAVICON_LEN {
        return None;
    }
    if value.starts_with("data:image/png;base64,")
        || value.starts_with("data:image/jpeg;base64,")
        || value.starts_with("data:image/webp;base64,")
    {
        Some(value)
    } else {
        None
    }
}

fn is_home_fixture_url(home_url: &str, candidate: &str) -> bool {
    !home_url.is_empty() && candidate.trim_end_matches('/') == home_url.trim_end_matches('/')
}

fn canonical_dedupe_key(url: &Url) -> String {
    let scheme = url.scheme().to_ascii_lowercase();
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let mut key = match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    };
    let trimmed_path = url.path().trim_end_matches('/');
    if !trimmed_path.is_empty() {
        key.push_str(trimmed_path);
    }
    if let Some(query) = url.query()
        && !query.is_empty()
    {
        key.push('?');
        key.push_str(query);
    }
    if let Some(fragment) = url.fragment()
        && !fragment.is_empty()
    {
        key.push('#');
        key.push_str(fragment);
    }
    key
}

fn origin_key(url: &Url) -> Option<String> {
    let scheme = url.scheme().to_ascii_lowercase();
    let host = url.host_str()?.to_ascii_lowercase();
    Some(match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

fn format_display_url(url: &Url) -> String {
    let raw = url.as_str();
    let stripped = if url.scheme() == "https" {
        raw.strip_prefix("https://").unwrap_or(raw)
    } else {
        raw
    };
    if url.path() == "/" && url.query().is_none() && url.fragment().is_none() {
        stripped.trim_end_matches('/').to_string()
    } else {
        stripped.to_string()
    }
}

fn clean_title(raw_title: &str, display_url: &str) -> String {
    let trimmed = raw_title.trim();
    if trimmed.is_empty() || trimmed == "New tab" {
        display_url.to_string()
    } else {
        trimmed.chars().take(160).collect()
    }
}

fn title_is_generic(title: &str, url: &str, display_url: &str) -> bool {
    let t = title.trim();
    t.is_empty() || t == "New tab" || t == url || t == display_url
}

fn score_match(query_lower: &str, query_tokens: &[&str], url: &Url, title: &str) -> Option<u8> {
    let full_url = url.as_str().to_ascii_lowercase();
    let scheme_stripped_url = full_url
        .strip_prefix("https://")
        .or_else(|| full_url.strip_prefix("http://"))
        .unwrap_or(&full_url);
    let www_stripped_url = scheme_stripped_url
        .strip_prefix("www.")
        .unwrap_or(scheme_stripped_url);

    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let host_with_port = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let www_stripped_host = host.strip_prefix("www.").unwrap_or(&host);
    let www_stripped_host_with_port = host_with_port
        .strip_prefix("www.")
        .unwrap_or(&host_with_port);

    let q_no_slash = query_lower.trim_end_matches('/');

    // Tier 0: exact host or exact URL match.
    if host == query_lower
        || host_with_port == query_lower
        || www_stripped_host == query_lower
        || www_stripped_host_with_port == query_lower
        || (!q_no_slash.is_empty()
            && (full_url.trim_end_matches('/') == q_no_slash
                || scheme_stripped_url.trim_end_matches('/') == q_no_slash
                || www_stripped_url.trim_end_matches('/') == q_no_slash))
    {
        return Some(0);
    }

    // Tier 1: prefix of host or URL.
    if host.starts_with(query_lower)
        || host_with_port.starts_with(query_lower)
        || www_stripped_host.starts_with(query_lower)
        || www_stripped_host_with_port.starts_with(query_lower)
        || full_url.starts_with(query_lower)
        || scheme_stripped_url.starts_with(query_lower)
        || www_stripped_url.starts_with(query_lower)
    {
        return Some(1);
    }

    let title_lower = title.to_ascii_lowercase();

    // Tier 2: prefix of title.
    if title_lower.starts_with(query_lower) {
        return Some(2);
    }

    // Tier 3: contiguous substring in host, URL, or title.
    if full_url.contains(query_lower) || title_lower.contains(query_lower) {
        return Some(3);
    }

    // Tier 4: multi-word query where every token matches host/URL or title.
    if query_tokens.len() > 1
        && query_tokens
            .iter()
            .all(|tok| full_url.contains(tok) || title_lower.contains(tok))
    {
        return Some(4);
    }

    None
}

fn search_provider_display_label(provider: SearchProvider) -> &'static str {
    match provider {
        SearchProvider::Google => "Google Search",
        SearchProvider::Brave => "Brave Search",
        SearchProvider::DuckDuckGo => "DuckDuckGo",
        SearchProvider::Bing => "Bing",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_address_suggestions<'a>(
    raw_query: &str,
    generation: u64,
    active_tab_id: u64,
    active_workspace_id: Option<String>,
    search_provider: SearchProvider,
    home_url: &str,
    open_tabs: &'a [SuggestionTabCandidate],
    history_entries: &'a [HistoryEntry],
    quick_sites: &'a QuickSiteStore,
    pinned_projects: &[PinnedProject],
) -> AddressSuggestionsResponse {
    let trimmed = raw_query.trim();
    if trimmed.is_empty() {
        return AddressSuggestionsResponse {
            generation,
            tab_id: active_tab_id,
            workspace_id: active_workspace_id,
            items: Vec::new(),
        };
    }

    // Build a local-only cached favicon index by canonical URL and origin so pinned projects
    // or entries missing a direct icon can reuse existing cached favicons without networking.
    // Borrow icons throughout indexing and ranking. Only copy the at most
    // six destination icons actually sent across IPC.
    let mut favicon_by_url: HashMap<String, &str> = HashMap::new();
    let mut favicon_by_origin: HashMap<String, &str> = HashMap::new();
    let mut index_favicon = |raw_url: &str, raw_fav: Option<&'a str>| {
        let Some(fav) = sanitize_cached_favicon(raw_fav) else {
            return;
        };
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return;
        };
        if !is_allowed_content_navigation(&parsed) {
            return;
        }
        favicon_by_url
            .entry(canonical_dedupe_key(&parsed))
            .or_insert(fav);
        if let Some(origin) = origin_key(&parsed) {
            favicon_by_origin.entry(origin).or_insert(fav);
        }
    };

    for tab in open_tabs {
        index_favicon(&tab.url, tab.favicon_data_url.as_deref());
    }
    for entry in history_entries {
        index_favicon(&entry.url, entry.favicon_data_url.as_deref());
    }
    for site in &quick_sites.sites {
        if !quick_sites.dismissed_origins.contains(&site.origin) {
            index_favicon(&site.url, site.favicon_data_url.as_deref());
        }
    }

    let query_lower = trimmed.to_ascii_lowercase();
    let query_tokens: Vec<&str> = query_lower.split_whitespace().collect();

    let mut deduped: HashMap<String, RankedCandidate> = HashMap::new();
    let mut insert_candidate = |kind: AddressSuggestionKind,
                                id: String,
                                raw_url: &str,
                                raw_title: &str,
                                raw_favicon: Option<&'a str>,
                                tab_id: Option<u64>,
                                recency_ms: u64| {
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return;
        };
        if !is_allowed_content_navigation(&parsed) || is_home_fixture_url(home_url, parsed.as_str())
        {
            return;
        }
        let display_url = format_display_url(&parsed);
        let title = clean_title(raw_title, &display_url);
        let Some(match_tier) = score_match(&query_lower, &query_tokens, &parsed, &title) else {
            return;
        };

        let key = canonical_dedupe_key(&parsed);
        let favicon = sanitize_cached_favicon(raw_favicon)
            .or_else(|| favicon_by_url.get(&key).copied())
            .or_else(|| {
                origin_key(&parsed).and_then(|origin| favicon_by_origin.get(&origin).copied())
            });

        let incoming = RankedCandidate {
            id,
            kind,
            title,
            url: parsed.to_string(),
            display_url,
            favicon_data_url: favicon,
            tab_id,
            match_tier,
            recency_ms,
        };

        if let Some(existing) = deduped.get_mut(&key) {
            let prefer_incoming = match (existing.kind, incoming.kind) {
                // Always preserve an open-tab match ("Switch to tab") over non-open-tab sources.
                (AddressSuggestionKind::OpenTab, k) if k != AddressSuggestionKind::OpenTab => false,
                (k, AddressSuggestionKind::OpenTab) if k != AddressSuggestionKind::OpenTab => true,
                (AddressSuggestionKind::OpenTab, AddressSuggestionKind::OpenTab) => {
                    (incoming.match_tier, std::cmp::Reverse(incoming.recency_ms))
                        < (existing.match_tier, std::cmp::Reverse(existing.recency_ms))
                }
                _ => {
                    (
                        incoming.match_tier,
                        incoming.kind.source_priority(),
                        std::cmp::Reverse(incoming.recency_ms),
                    ) < (
                        existing.match_tier,
                        existing.kind.source_priority(),
                        std::cmp::Reverse(existing.recency_ms),
                    )
                }
            };

            let best_tier = existing.match_tier.min(incoming.match_tier);
            let best_recency = existing.recency_ms.max(incoming.recency_ms);

            if prefer_incoming {
                let fallback_favicon = existing.favicon_data_url;
                let fallback_title = existing.title.clone();
                let incoming_generic =
                    title_is_generic(&incoming.title, &incoming.url, &incoming.display_url);
                let existing_generic =
                    title_is_generic(&fallback_title, &existing.url, &existing.display_url);

                *existing = incoming;
                existing.match_tier = best_tier;
                existing.recency_ms = best_recency;
                if existing.favicon_data_url.is_none() {
                    existing.favicon_data_url = fallback_favicon;
                }
                if incoming_generic && !existing_generic {
                    existing.title = fallback_title;
                }
            } else {
                existing.match_tier = best_tier;
                existing.recency_ms = best_recency;
                if existing.favicon_data_url.is_none() {
                    existing.favicon_data_url = incoming.favicon_data_url;
                }
                if title_is_generic(&existing.title, &existing.url, &existing.display_url)
                    && !title_is_generic(&incoming.title, &incoming.url, &incoming.display_url)
                {
                    existing.title = incoming.title;
                }
            }
        } else {
            deduped.insert(key, incoming);
        }
    };

    // 1. Open tabs in the current window and workspace (excluding the already-active tab).
    for tab in open_tabs {
        if tab.id == active_tab_id {
            continue;
        }
        insert_candidate(
            AddressSuggestionKind::OpenTab,
            format!("open-tab:{}", tab.id),
            &tab.url,
            &tab.title,
            tab.favicon_data_url.as_deref(),
            Some(tab.id),
            tab.last_active_ms,
        );
    }

    // 2. Local history store.
    for entry in history_entries {
        insert_candidate(
            AddressSuggestionKind::History,
            format!("history:{}", entry.id),
            &entry.url,
            &entry.title,
            entry.favicon_data_url.as_deref(),
            None,
            entry.visited_at_ms,
        );
    }

    // 3. Local quick-sites store (excluding dismissed origins).
    for site in &quick_sites.sites {
        if quick_sites.dismissed_origins.contains(&site.origin) {
            continue;
        }
        insert_candidate(
            AddressSuggestionKind::QuickSite,
            format!("quick-site:{}", site.origin),
            &site.url,
            &site.title,
            site.favicon_data_url.as_deref(),
            None,
            site.last_visited_ms,
        );
    }

    // 4. Local pinned projects.
    for project in pinned_projects {
        insert_candidate(
            AddressSuggestionKind::PinnedProject,
            format!("pinned-project:{}", project.id),
            &project.url,
            &project.label,
            None,
            None,
            project.pinned_at_ms,
        );
    }

    let mut ranked: Vec<RankedCandidate> = deduped.into_values().collect();
    ranked.sort_by(|a, b| {
        a.match_tier
            .cmp(&b.match_tier)
            .then_with(|| b.recency_ms.cmp(&a.recency_ms))
            .then_with(|| a.kind.source_priority().cmp(&b.kind.source_priority()))
            .then_with(|| a.url.cmp(&b.url))
            .then_with(|| a.id.cmp(&b.id))
    });
    ranked.truncate(MAX_DESTINATION_SUGGESTIONS);

    let mut items: Vec<AddressSuggestionItem> = ranked
        .into_iter()
        .map(|candidate| AddressSuggestionItem {
            id: candidate.id,
            kind: candidate.kind,
            title: candidate.title,
            url: Some(candidate.url),
            display_url: candidate.display_url,
            favicon_data_url: candidate.favicon_data_url.map(str::to_owned),
            tab_id: candidate.tab_id,
            search_query: None,
        })
        .collect();

    if matches!(
        parse_address_bar_input(trimmed, search_provider),
        Ok(ResolvedInput::Search { .. })
    ) {
        items.push(AddressSuggestionItem {
            id: format!("search:{trimmed}"),
            kind: AddressSuggestionKind::Search,
            title: trimmed.to_string(),
            url: None,
            display_url: search_provider_display_label(search_provider).to_string(),
            favicon_data_url: None,
            tab_id: None,
            search_query: Some(trimmed.to_string()),
        });
    }

    AddressSuggestionsResponse {
        generation,
        tab_id: active_tab_id,
        workspace_id: active_workspace_id,
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryStore;
    use crate::pinned_projects::PinnedProjectStore;

    const SAMPLE_PNG: &str = "data:image/png;base64,iVBORw0KGgo=";

    #[test]
    fn ranks_exact_and_prefix_host_before_title_prefix_before_substring_and_breaks_ties_by_recency()
    {
        let mut history = HistoryStore::default();
        // Substring match (newest recency, still must rank after prefix host and title prefix).
        history.record_visit(
            "https://example.org/learn/rust-guide",
            "Guide to Rust",
            None,
            90_000,
        );
        // Title prefix match.
        history.record_visit(
            "https://blog.example.net/article",
            "Rust compiler internals",
            None,
            80_000,
        );
        // Older host prefix match.
        history.record_visit("https://rust-lang.org/", "Rust Language", None, 40_000);
        // Newer host prefix match (beats older host prefix via recency).
        history.record_visit("https://rustup.rs/", "Rustup Installer", None, 60_000);

        let response = build_address_suggestions(
            "rust",
            7,
            1,
            Some("ws-1".to_string()),
            SearchProvider::Google,
            "http://127.0.0.1:41234/",
            &[],
            history.entries(),
            &QuickSiteStore::default(),
            &[],
        );

        assert_eq!(response.generation, 7);
        assert_eq!(response.tab_id, 1);
        assert_eq!(response.workspace_id.as_deref(), Some("ws-1"));

        let urls: Vec<Option<&str>> = response.items.iter().map(|i| i.url.as_deref()).collect();
        assert_eq!(
            urls,
            vec![
                Some("https://rustup.rs/"),
                Some("https://rust-lang.org/"),
                Some("https://blog.example.net/article"),
                Some("https://example.org/learn/rust-guide"),
                None, // final search row because "rust" is a query
            ]
        );
        let last = response.items.last().unwrap();
        assert_eq!(last.kind, AddressSuggestionKind::Search);
        assert_eq!(last.search_query.as_deref(), Some("rust"));
        assert_eq!(last.display_url, "Google Search");
    }

    #[test]
    fn deduplicates_equivalent_urls_prefers_open_tab_and_inherits_cached_favicon() {
        let open_tabs = vec![
            // Active tab (id 1) must not be offered as "Switch to tab".
            SuggestionTabCandidate {
                id: 1,
                title: "Docs Active".to_string(),
                url: "https://docs.rs/".to_string(),
                favicon_data_url: None,
                last_active_ms: 50_000,
            },
            // Background open tab (id 2) with equivalent URL to history entry.
            SuggestionTabCandidate {
                id: 2,
                title: "Tauri Docs".to_string(),
                url: "https://docs.rs/tauri/".to_string(),
                favicon_data_url: None,
                last_active_ms: 40_000,
            },
        ];

        let mut history = HistoryStore::default();
        history.record_visit(
            "https://DOCS.RS:443/tauri",
            "Tauri Docs",
            Some(SAMPLE_PNG.to_string()),
            45_000,
        );

        let response = build_address_suggestions(
            "docs.rs/tauri",
            3,
            1,
            None,
            SearchProvider::Brave,
            "http://127.0.0.1:41234/",
            &open_tabs,
            history.entries(),
            &QuickSiteStore::default(),
            &[],
        );

        // Input parses as a URL, so no search row is appended, and equivalent URLs dedupe to 1 row.
        assert_eq!(response.items.len(), 1);
        let item = &response.items[0];
        assert_eq!(item.kind, AddressSuggestionKind::OpenTab);
        assert_eq!(item.tab_id, Some(2));
        assert_eq!(item.url.as_deref(), Some("https://docs.rs/tauri/"));
        assert_eq!(item.favicon_data_url.as_deref(), Some(SAMPLE_PNG));
        assert_eq!(item.search_query, None);
    }

    #[test]
    fn caps_destinations_at_six_supports_all_local_sources_and_blocks_unsafe_or_remote_icons() {
        let mut history = HistoryStore::default();
        for i in 1..=8 {
            history.record_visit(
                &format!("https://dev{i}.example.com/app"),
                &format!("Dev App {i}"),
                None,
                10_000 + i * 1000,
            );
        }

        let mut quick_sites = QuickSiteStore::default();
        quick_sites.record_visit("https://dev-quick.example.com/", "Dev Quick", None, 50_000);
        quick_sites.record_visit(
            "https://dev-dismissed.example.com/",
            "Dev Dismissed",
            None,
            99_000,
        );
        quick_sites.remove_origin("https://dev-dismissed.example.com");

        let mut pinned = PinnedProjectStore::default();
        pinned
            .pin("localhost:5173", Some("Dev Local Vite"))
            .unwrap();

        let open_tabs = vec![SuggestionTabCandidate {
            id: 9,
            title: "Dev Remote Favicon Tab".to_string(),
            url: "https://dev-tab.example.com/".to_string(),
            // Remote URL favicon must be stripped to prevent network fetches.
            favicon_data_url: Some("https://dev-tab.example.com/favicon.ico".to_string()),
            last_active_ms: 80_000,
        }];

        let response = build_address_suggestions(
            "dev",
            12,
            0,
            Some("default".to_string()),
            SearchProvider::Brave,
            "http://127.0.0.1:41234/",
            &open_tabs,
            history.entries(),
            &quick_sites,
            &pinned.list(),
        );

        // 6 destination rows + 1 search row = 7 total.
        assert_eq!(response.items.len(), MAX_DESTINATION_SUGGESTIONS + 1);
        assert!(
            response
                .items
                .iter()
                .all(|item| item.url.as_deref() != Some("https://dev-dismissed.example.com/"))
        );
        let tab_row = response
            .items
            .iter()
            .find(|item| item.kind == AddressSuggestionKind::OpenTab)
            .expect("open tab should rank in top 6");
        assert_eq!(tab_row.favicon_data_url, None);

        let search_row = response.items.last().unwrap();
        assert_eq!(search_row.kind, AddressSuggestionKind::Search);
        assert_eq!(search_row.display_url, "Brave Search");

        // Blank query returns empty list; unsupported schemes produce no search row.
        assert!(
            build_address_suggestions(
                "   ",
                13,
                0,
                None,
                SearchProvider::Google,
                "http://127.0.0.1:41234/",
                &open_tabs,
                history.entries(),
                &quick_sites,
                &pinned.list(),
            )
            .items
            .is_empty()
        );
        assert!(
            build_address_suggestions(
                "javascript:alert(1)",
                14,
                0,
                None,
                SearchProvider::Google,
                "http://127.0.0.1:41234/",
                &open_tabs,
                history.entries(),
                &quick_sites,
                &pinned.list(),
            )
            .items
            .is_empty()
        );

        // Verify exact camelCase JSON wire shape expected by frontend.
        let json = serde_json::to_value(&response).expect("serialize suggestions response");
        assert_eq!(json["generation"], 12);
        assert_eq!(json["tabId"], 0);
        assert_eq!(json["workspaceId"], "default");
        let first = &json["items"][0];
        assert!(first.get("id").is_some());
        assert!(first.get("kind").is_some());
        assert!(first.get("title").is_some());
        assert!(first.get("url").is_some());
        assert!(first.get("displayUrl").is_some());
        assert!(first.get("faviconDataUrl").is_some());
        assert!(first.get("tabId").is_some());
        assert!(first.get("searchQuery").is_some());
    }
}
