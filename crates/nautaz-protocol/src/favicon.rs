//! Spec 012: favicon of a space for the desktop observer (pure model, no CEF).
//!
//! The engine reports the page's icon URLs (`on_favicon_urlchange`) and downloads one
//! through the page's own browser (`download_image`); this model decides which URL to
//! fetch, rejects results that arrive after the page moved on, and clears the icon when
//! the page changes origin so a stale site logo is never shown.

/// Largest decoded favicon kept in memory (pixels per side).
pub const MAX_FAVICON_SIDE: u32 = 256;

/// Decoded favicon, RGBA 8-bit, not premultiplied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaviconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl FaviconImage {
    /// `None` unless the buffer matches the size and the size is sane.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let valid = (1..=MAX_FAVICON_SIDE).contains(&width)
            && (1..=MAX_FAVICON_SIDE).contains(&height)
            && rgba.len() == width as usize * height as usize * 4;
        valid.then_some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Origin used to decide when the icon no longer belongs to the page
/// (`scheme://host:port`, lowercase; schemes without authority use `scheme:`).
pub fn page_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once(':')?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let Some(rest) = rest.strip_prefix("//") else {
        return Some(format!("{scheme}:"));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    Some(format!("{scheme}://{host}"))
}

/// First icon URL Nautaz may fetch: http(s) or an inline `data:image/…`.
pub fn choose_favicon_url(urls: &[String]) -> Option<String> {
    urls.iter()
        .map(|u| u.trim())
        .find(|u| {
            let lower = u.to_ascii_lowercase();
            lower.starts_with("https://")
                || lower.starts_with("http://")
                || lower.starts_with("data:image/")
        })
        .map(str::to_owned)
}

#[derive(Debug, Clone, Default)]
pub struct FaviconState {
    origin: Option<String>,
    /// URL of the shown icon, or of the download in flight.
    url: Option<String>,
    pending: bool,
    image: Option<FaviconImage>,
    /// Changes whenever the shown icon changes (new image or cleared).
    generation: u64,
}

impl FaviconState {
    pub fn image(&self) -> Option<&FaviconImage> {
        self.image.as_ref()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// The page committed `page_url`; a new origin drops the old icon until its own arrives.
    pub fn observe_page(&mut self, page_url: &str) {
        let origin = page_origin(page_url);
        if origin.is_none() || origin == self.origin {
            return;
        }
        self.origin = origin;
        self.url = None;
        self.pending = false;
        if self.image.take().is_some() {
            self.generation += 1;
        }
    }

    /// The page declared its icons. Returns the URL to download, if any. Without a usable
    /// URL the current icon is dropped (the page no longer declares one).
    pub fn declare(&mut self, page_url: &str, urls: &[String]) -> Option<String> {
        self.observe_page(page_url);
        let Some(url) = choose_favicon_url(urls) else {
            self.url = None;
            self.pending = false;
            if self.image.take().is_some() {
                self.generation += 1;
            }
            return None;
        };
        if self.url.as_deref() == Some(url.as_str()) && (self.pending || self.image.is_some()) {
            return None;
        }
        self.url = Some(url.clone());
        self.pending = true;
        Some(url)
    }

    /// A download finished. Results for another URL (the page moved on) are ignored; a
    /// failure keeps no icon, so the UI shows its neutral placeholder.
    pub fn complete(&mut self, url: &str, image: Option<FaviconImage>) -> bool {
        if !self.pending || self.url.as_deref() != Some(url) {
            return false;
        }
        self.pending = false;
        let changed = image != self.image;
        self.image = image;
        if changed {
            self.generation += 1;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(px: u8) -> FaviconImage {
        FaviconImage::new(2, 2, vec![px; 16]).unwrap()
    }

    #[test]
    fn spec012_origin_ignores_path_and_credentials() {
        assert_eq!(
            page_origin("HTTPS://user:pw@Example.org:8443/a?b#c").as_deref(),
            Some("https://example.org:8443")
        );
        assert_eq!(page_origin("about:blank").as_deref(), Some("about:"));
        assert_eq!(
            page_origin("file:///tmp/a.html").as_deref(),
            Some("file://")
        );
        assert_eq!(page_origin("no scheme"), None);
        assert_eq!(page_origin(""), None);
    }

    #[test]
    fn spec012_only_http_or_inline_images_are_fetched() {
        let urls = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            choose_favicon_url(&urls(&["chrome://x", " https://a.org/f.ico", "http://b"]))
                .as_deref(),
            Some("https://a.org/f.ico")
        );
        assert_eq!(
            choose_favicon_url(&urls(&["data:image/png;base64,AA"])).as_deref(),
            Some("data:image/png;base64,AA")
        );
        assert_eq!(
            choose_favicon_url(&urls(&["file:///x.ico", "javascript:1"])),
            None
        );
        assert_eq!(choose_favicon_url(&[]), None);
    }

    #[test]
    fn spec012_image_buffer_must_match_its_size() {
        assert!(FaviconImage::new(2, 2, vec![0; 16]).is_some());
        assert!(FaviconImage::new(2, 2, vec![0; 15]).is_none());
        assert!(FaviconImage::new(0, 2, vec![]).is_none());
        assert!(FaviconImage::new(512, 512, vec![0; 512 * 512 * 4]).is_none());
    }

    #[test]
    fn spec012_download_once_and_show_the_result() {
        let mut state = FaviconState::default();
        let urls = vec!["https://a.org/f.ico".to_string()];
        assert_eq!(
            state.declare("https://a.org/", &urls).as_deref(),
            Some("https://a.org/f.ico")
        );
        // Same URL while pending or shown: no second download.
        assert_eq!(state.declare("https://a.org/p2", &urls), None);
        let before = state.generation();
        assert!(state.complete("https://a.org/f.ico", Some(icon(1))));
        assert!(state.generation() > before);
        assert_eq!(state.image(), Some(&icon(1)));
        assert_eq!(state.declare("https://a.org/p3", &urls), None);
    }

    #[test]
    fn spec012_new_origin_clears_and_stale_results_are_ignored() {
        let mut state = FaviconState::default();
        let a = vec!["https://a.org/f.ico".to_string()];
        state.declare("https://a.org/", &a);
        state.complete("https://a.org/f.ico", Some(icon(1)));
        let shown = state.generation();
        // Same origin, other path: the icon stays.
        state.observe_page("https://a.org/other");
        assert_eq!(state.generation(), shown);
        // New origin: cleared at once.
        state.observe_page("https://b.org/");
        assert!(state.image().is_none());
        assert!(state.generation() > shown);
        // A late result for the old URL does not bring the old logo back.
        assert!(!state.complete("https://a.org/f.ico", Some(icon(1))));
        assert!(state.image().is_none());
        let b = vec!["https://b.org/i.png".to_string()];
        assert_eq!(
            state.declare("https://b.org/", &b).as_deref(),
            Some("https://b.org/i.png")
        );
        // Failure: no icon, the UI keeps its placeholder.
        assert!(!state.complete("https://b.org/i.png", None));
        assert!(state.image().is_none());
        // After a failure the same URL may be retried when declared again.
        assert_eq!(
            state.declare("https://b.org/", &b).as_deref(),
            Some("https://b.org/i.png")
        );
    }

    #[test]
    fn spec012_page_without_icons_drops_the_old_one() {
        let mut state = FaviconState::default();
        state.declare("https://a.org/", &["https://a.org/f.ico".to_string()]);
        state.complete("https://a.org/f.ico", Some(icon(1)));
        assert_eq!(state.declare("https://a.org/x", &[]), None);
        assert!(state.image().is_none());
    }
}
