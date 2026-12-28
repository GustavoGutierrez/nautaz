//! Which servers may answer (A09). Pure.

use nautaz_update::{Result, UpdateError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Release,
    File,
}

/// `(host, start of the path)`.
#[derive(Debug, Clone)]
pub struct Origins {
    release: Vec<(String, String)>,
    file: Vec<(String, String)>,
}

impl Origins {
    /// `latest.json` on nautaz.dev; the files on this project's GitHub releases, which
    /// GitHub serves by redirecting to its assets host; and Firefox from Mozilla, which
    /// Nautaz never serves itself (spec 047). The signed release names each file and its hash.
    pub fn published() -> Self {
        let at = |host: &str, path: &str| (host.to_owned(), path.to_owned());
        Self {
            release: vec![at("nautaz.dev", "/latest.json")],
            file: vec![
                at("github.com", "/GustavoGutierrez/nautaz/releases/download/"),
                at(
                    "release-assets.githubusercontent.com",
                    "/github-production-release-asset/",
                ),
                at("archive.mozilla.org", "/pub/firefox/releases/"),
            ],
        }
    }

    /// Debug builds: everything from the server of `url`.
    #[cfg(debug_assertions)]
    pub fn only(url: &str) -> Result<Self> {
        let (host, _) = split(url)?;
        let all = vec![(host.to_owned(), "/".to_owned())];
        Ok(Self {
            release: all.clone(),
            file: all,
        })
    }

    pub fn check(&self, url: &str, purpose: Purpose) -> Result<()> {
        let (host, path) = split(url)?;
        let allowed = match purpose {
            Purpose::Release => &self.release,
            Purpose::File => &self.file,
        };
        // `..` could leave the allowed folder once the server resolves it.
        let plain = !path.contains("/.") && !path.contains("%2e") && !path.contains("%2E");
        if plain
            && allowed
                .iter()
                .any(|(name, start)| name == host && path.starts_with(start.as_str()))
        {
            return Ok(());
        }
        Err(refused(format!("{} is not an expected origin", shown(url))))
    }
}

fn refused(why: String) -> UpdateError {
    UpdateError::new("UPDATE_ORIGIN", why)
}

/// `(host with its port, path with its query)`; only plain HTTPS URLs.
fn split(url: &str) -> Result<(&str, &str)> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| refused(format!("{} is not HTTPS", shown(url))))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let plain = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-:".contains(&b));
    if !plain || url.bytes().any(|b| !b.is_ascii_graphic() || b == b'\\') {
        return Err(refused(format!("{} is not a plain address", shown(url))));
    }
    Ok((host, path))
}

/// The address a `Location` header points to.
pub fn join(from: &str, location: &str) -> Result<String> {
    if location.starts_with('/') && !location.starts_with("//") {
        let (host, _) = split(from)?;
        return Ok(format!("https://{host}{location}"));
    }
    split(location).map(|_| location.to_owned())
}

/// Without the query: GitHub signs its download addresses there.
pub fn shown(url: &str) -> String {
    let text: String = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    if text.is_empty() {
        "(nothing)".into()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(url: &str, purpose: Purpose) -> bool {
        Origins::published().check(url, purpose).is_ok()
    }

    #[test]
    fn a09_only_the_expected_origins_answer() {
        use Purpose::{File, Release};
        let asset = "https://github.com/GustavoGutierrez/nautaz/releases/download/v1/n.deb";
        assert!(allowed("https://nautaz.dev/latest.json", Release));
        assert!(allowed(asset, File));
        let served = "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r&sig=x";
        assert!(allowed(served, File));
        let mozilla = "https://archive.mozilla.org/pub/firefox/releases/162.0.2/linux-x86_64/en-US/firefox-162.0.2.tar.xz";
        assert!(allowed(mozilla, File));
        assert!(!allowed(mozilla, Release));
        // Each purpose has its own.
        assert!(!allowed(asset, Release));
        assert!(!allowed("https://nautaz.dev/latest.json", File));
        for url in [
            "http://github.com/GustavoGutierrez/nautaz/releases/download/v1/n.deb",
            "https://github.com/other/nautaz/releases/download/v1/n.deb",
            "https://github.com/GustavoGutierrez/nautaz/releases/download/../../../x/n.deb",
            "https://github.com/GustavoGutierrez/nautaz/releases/download/%2e%2e/n.deb",
            "https://github.com.evil.dev/GustavoGutierrez/nautaz/releases/download/v1/n.deb",
            "https://github.com:444/GustavoGutierrez/nautaz/releases/download/v1/n.deb",
            "https://github.com@evil.dev/GustavoGutierrez/nautaz/releases/download/v1/n.deb",
            "https://GITHUB.com/GustavoGutierrez/nautaz/releases/download/v1/n.deb",
            "https://raw.githubusercontent.com/GustavoGutierrez/nautaz/main/n.deb",
            // Mozilla's releases and nothing else of Mozilla.
            "http://archive.mozilla.org/pub/firefox/releases/1/f.tar.xz",
            "https://archive.mozilla.org/pub/firefox/nightly/1/f.tar.xz",
            "https://archive.mozilla.org/pub/firefox/releases",
            "https://archive.mozilla.org/pub/firefox/releases/../nightly/f.tar.xz",
            "https://archive.mozilla.org/pub/thunderbird/releases/1/f.tar.xz",
            "https://download.mozilla.org/pub/firefox/releases/1/f.tar.xz",
            "https://archive.mozilla.org.evil.dev/pub/firefox/releases/1/f.tar.xz",
            "file:///etc/passwd",
            "",
        ] {
            let error = Origins::published().check(url, File).unwrap_err();
            assert_eq!(error.code, "UPDATE_ORIGIN", "{url}");
        }
    }

    #[test]
    fn a09_redirects_are_resolved_against_the_same_server() {
        let from = "https://github.com/a/b?x";
        assert_eq!(join(from, "/c?d").unwrap(), "https://github.com/c?d");
        assert_eq!(join(from, "https://x.dev/").unwrap(), "https://x.dev/");
        for location in ["//evil.dev/x", "http://github.com/x", "x", ""] {
            assert!(join(from, location).is_err(), "{location:?}");
        }
    }

    #[test]
    fn a09_messages_do_not_carry_signed_addresses() {
        assert_eq!(shown("https://x.dev/a?sig=secret"), "https://x.dev/a");
    }
}
