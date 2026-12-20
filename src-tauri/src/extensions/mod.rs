pub mod bettermarks;

use std::path::{Path, PathBuf};
use url::Url;

pub const MAX_DISABLED_EXTENSIONS: usize = 64;

/// Explicit least-privilege permission capabilities for Nimble's built-in extension model.
///
/// Third-party extension sideloading is disabled by default; only compile-time-bundled
/// first-party extensions declared in [`BUILTIN_EXTENSION_POLICIES`] may be hosted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionPermission {
    BookmarksStorage,
    TabsReadWeb,
    TabsOpenWeb,
    FilesImportExport,
    NetworkFavicons,
    NetworkRemoteBackgrounds,
    UiAppearance,
    UiShortcuts,
}

#[derive(Debug, Clone, Copy)]
pub struct BuiltInExtensionPolicy {
    pub id: &'static str,
    #[allow(dead_code)]
    pub name: &'static str,
    pub permissions: &'static [ExtensionPermission],
}

pub const BETTERMARKS_POLICY: BuiltInExtensionPolicy = BuiltInExtensionPolicy {
    id: bettermarks::BETTERMARKS_EXT_ID,
    name: "BetterMarks",
    permissions: &[
        ExtensionPermission::BookmarksStorage,
        ExtensionPermission::TabsReadWeb,
        ExtensionPermission::TabsOpenWeb,
        ExtensionPermission::FilesImportExport,
        ExtensionPermission::NetworkFavicons,
        ExtensionPermission::NetworkRemoteBackgrounds,
        ExtensionPermission::UiAppearance,
        ExtensionPermission::UiShortcuts,
    ],
};

pub const BUILTIN_EXTENSION_POLICIES: &[BuiltInExtensionPolicy] = &[BETTERMARKS_POLICY];

pub fn builtin_extension_policy(extension_id: &str) -> Option<&'static BuiltInExtensionPolicy> {
    BUILTIN_EXTENSION_POLICIES
        .iter()
        .find(|policy| policy.id.eq_ignore_ascii_case(extension_id))
}

pub fn policy_has_permission(extension_id: &str, required: ExtensionPermission) -> bool {
    builtin_extension_policy(extension_id)
        .is_some_and(|policy| policy.permissions.contains(&required))
}

pub fn extension_data_dir(profile_dir: &Path, extension_id: &str) -> PathBuf {
    profile_dir.join("extensions").join(extension_id)
}

pub fn is_valid_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn sanitize_disabled_extension_ids(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.len() > MAX_DISABLED_EXTENSIONS {
        return Err(format!(
            "disabledExtensions exceeds maximum length of {MAX_DISABLED_EXTENSIONS}"
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    for entry in raw {
        let normalized = entry.trim().to_ascii_lowercase();
        if !is_valid_extension_id(&normalized) {
            return Err(format!(
                "disabledExtensions contains invalid extension id '{entry}'"
            ));
        }
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    Ok(out)
}

/// Returns `true` iff `url` is a standard web `http://` or `https://` URL that does NOT point
/// to Nimble's internal loopback fixture server (new-tab/settings/internal routes) or non-web
/// schemes (`about:`, `tauri:`, `nimble:`, `file:`, `data:`, `javascript:`, `blob:`).
pub fn is_extension_accessible_web_url(url: &Url, internal_fixture_base: Option<&str>) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if url.host_str().is_none() {
        return false;
    }
    if let Some(fixture_base) = internal_fixture_base
        && let Ok(fixture_url) = Url::parse(fixture_base)
        && url.origin() == fixture_url.origin()
    {
        return false;
    }
    true
}

pub fn is_safe_asset_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
