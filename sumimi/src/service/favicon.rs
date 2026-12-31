//! The logo of a website — **the instance fetches it, not the reader's browser.**
//!
//! ⇒ ⇒ Why: a reader's browser asking the tracked site for its icon tells
//! that site who is reading the dashboard ⇒ ⇒. The instance asks once, keeps
//! the answer, and the reader never leaves the instance ⇒ ⇒.
//!
//! ⇒ ⇒ It is the same shape as the uptime check, which already asks the
//! tracked site whether it is there ⇒ ⇒ — the instance talks to the sites it
//! measures, and the reader's browser talks only to the instance ⇒ ⇒.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The largest icon we keep — an icon is small; a page is not.
const MAX_BYTES: u64 = 256 * 1024;

/// How long the instance waits for the site.
const TIMEOUT: Duration = Duration::from_secs(5);

/// How long a cached icon is good for, in seconds.
pub const MAX_AGE: u64 = 86_400;

/// The file the icon of a website is kept in.
pub fn path(dir: &Path, website_id: &str) -> PathBuf {
    dir.join("favicons").join(format!("{website_id}.ico"))
}

/// The icon of a website: **the one we have, or the one we fetch.**
///
/// The answer is kept on disk ⇒ ⇒ — one request per site, not one per reader
/// ⇒ ⇒.
pub fn get(dir: &Path, website_id: &str, domain: &str) -> Option<(Vec<u8>, &'static str)> {
    let file = path(dir, website_id);
    if let Ok(bytes) = std::fs::read(&file) {
        if !bytes.is_empty() {
            let kind = content_type(&bytes);
            return Some((bytes, kind));
        }
    }

    let (bytes, kind) = fetch(domain)?;
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&file, &bytes);
    Some((bytes, kind))
}

/// Ask a site for its icon.
fn fetch(domain: &str) -> Option<(Vec<u8>, &'static str)> {
    let url = icon_url(domain)?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .build()
        .new_agent();

    let mut response = agent.get(&url).call().ok()?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    let kind = content_type(&bytes);
    Some((bytes, kind))
}

/// The URL of a site's icon.
fn icon_url(domain: &str) -> Option<String> {
    let text = domain.trim();
    if text.is_empty() {
        return None;
    }
    let base = if text.starts_with("http://") || text.starts_with("https://") {
        text.trim_end_matches('/').to_string()
    } else {
        format!("https://{text}")
    };
    Some(format!("{base}/favicon.ico"))
}

/// The kind of icon the bytes are — **by the bytes, not by what the site said.**
pub fn content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        "image/svg+xml"
    } else {
        "image/x-icon"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_url_is_built_from_the_domain() {
        assert_eq!(
            icon_url("example.com").as_deref(),
            Some("https://example.com/favicon.ico")
        );
        assert_eq!(
            icon_url("https://example.com/").as_deref(),
            Some("https://example.com/favicon.ico")
        );
        assert_eq!(icon_url("  "), None);
    }

    #[test]
    fn the_kind_is_read_from_the_bytes() {
        assert_eq!(content_type(b"\x89PNG\r\n\x1a\n"), "image/png");
        assert_eq!(content_type(b"GIF89a"), "image/gif");
        assert_eq!(content_type(b"<svg xmlns="), "image/svg+xml");
        assert_eq!(content_type(b"\x00\x00\x01\x00"), "image/x-icon");
    }
}
