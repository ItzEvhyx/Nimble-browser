pub mod bettermarks;

use std::path::{Path, PathBuf};

pub fn extension_data_dir(profile_dir: &Path, extension_id: &str) -> PathBuf {
    profile_dir.join("extensions").join(extension_id)
}

pub fn is_safe_asset_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
