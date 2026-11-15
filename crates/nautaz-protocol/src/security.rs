//! Spec 012: connection security shown next to a space URL (pure model, no CEF).
//!
//! The engine reads Chromium's real SSL status of the visible navigation entry
//! (`is_secure_connection`, certificate status, content status) and records it with the
//! URL it belongs to. The UI never infers "secure" from the `https://` prefix alone: until
//! facts for the current URL exist, an HTTPS page shows only its URL.

/// SSL facts of one committed URL, as Chromium reported them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SslFacts {
    pub url: String,
    pub secure: bool,
    /// `cef_cert_status_t` bit set.
    pub cert_status: u32,
    /// `cef_ssl_content_status_t` bit set (1 displayed, 2 ran insecure content).
    pub content_status: u32,
}

/// Certificate status bits that are errors (Chromium `IsCertStatusError`): revocation
/// "could not check" bits, EV and the revocation-checking flag are not errors.
pub const CERT_STATUS_ERROR_MASK: u32 = 1 // common name invalid
    | 2 // date invalid
    | 4 // authority invalid
    | 64 // revoked
    | 128 // invalid
    | 256 // weak signature algorithm
    | 1024 // non-unique name
    | 2048 // weak key
    | 8192 // pinned key missing
    | 16384 // name constraint violation
    | 32768 // validity too long
    | 1_048_576; // CT compliance failed

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityIssue {
    Certificate,
    MixedContent,
    /// HTTPS URL whose connection Chromium does not consider secure.
    NotSecure,
}

/// What the URL row shows before the URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlSecurity {
    /// HTTPS with a secure connection, valid certificate and no insecure content.
    Secure,
    Warning(SecurityIssue),
    /// Plain HTTP to a remote host.
    Insecure,
    /// Plain HTTP to this machine (localhost, loopback).
    Local,
    /// about:, data:, file:, blob: and other non-network schemes.
    Neutral,
    /// No URL, or HTTPS without facts for this URL yet: show the URL only.
    Unknown,
}

fn host_of(rest: &str) -> String {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    host.to_ascii_lowercase()
}

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "::1"
        || host
            .strip_prefix("127.")
            .is_some_and(|rest| rest.split('.').count() == 3)
}

pub fn url_security(url: &str, facts: Option<&SslFacts>) -> UrlSecurity {
    let Some((scheme, rest)) = url.split_once(':') else {
        return UrlSecurity::Unknown;
    };
    match scheme.to_ascii_lowercase().as_str() {
        "https" | "wss" => {
            let Some(facts) = facts.filter(|f| f.url == url) else {
                return UrlSecurity::Unknown;
            };
            if facts.cert_status & CERT_STATUS_ERROR_MASK != 0 {
                UrlSecurity::Warning(SecurityIssue::Certificate)
            } else if !facts.secure {
                UrlSecurity::Warning(SecurityIssue::NotSecure)
            } else if facts.content_status != 0 {
                UrlSecurity::Warning(SecurityIssue::MixedContent)
            } else {
                UrlSecurity::Secure
            }
        }
        "http" | "ws" => {
            let host = host_of(rest.strip_prefix("//").unwrap_or(rest));
            if is_local_host(&host) {
                UrlSecurity::Local
            } else {
                UrlSecurity::Insecure
            }
        }
        "" => UrlSecurity::Unknown,
        _ => UrlSecurity::Neutral,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(url: &str, secure: bool, cert: u32, content: u32) -> SslFacts {
        SslFacts {
            url: url.into(),
            secure,
            cert_status: cert,
            content_status: content,
        }
    }

    #[test]
    fn spec012_https_needs_real_facts_for_this_url() {
        let url = "https://developer.mozilla.org/es/";
        assert_eq!(url_security(url, None), UrlSecurity::Unknown);
        // Facts of another URL (the page moved on) do not count.
        let old = facts("https://a.org/", true, 0, 0);
        assert_eq!(url_security(url, Some(&old)), UrlSecurity::Unknown);
        let ok = facts(url, true, 0, 0);
        assert_eq!(url_security(url, Some(&ok)), UrlSecurity::Secure);
        // EV and revocation-check flags are not errors.
        let ev = facts(url, true, 65_536 | 131_072 | 16 | 32, 0);
        assert_eq!(url_security(url, Some(&ev)), UrlSecurity::Secure);
    }

    #[test]
    fn spec012_https_problems_are_warnings() {
        let url = "https://self-signed.local/";
        let cert = facts(url, false, 4, 0);
        assert_eq!(
            url_security(url, Some(&cert)),
            UrlSecurity::Warning(SecurityIssue::Certificate)
        );
        let mixed = facts(url, true, 0, 1);
        assert_eq!(
            url_security(url, Some(&mixed)),
            UrlSecurity::Warning(SecurityIssue::MixedContent)
        );
        let ran = facts(url, true, 0, 2);
        assert_eq!(
            url_security(url, Some(&ran)),
            UrlSecurity::Warning(SecurityIssue::MixedContent)
        );
        let not_secure = facts(url, false, 0, 0);
        assert_eq!(
            url_security(url, Some(&not_secure)),
            UrlSecurity::Warning(SecurityIssue::NotSecure)
        );
    }

    #[test]
    fn spec012_http_is_insecure_unless_local() {
        assert_eq!(
            url_security("http://example.org/", None),
            UrlSecurity::Insecure
        );
        assert_eq!(
            url_security("HTTP://Example.org:8080/x", None),
            UrlSecurity::Insecure
        );
        assert_eq!(
            url_security("http://127.0.0.1:43389/doc", None),
            UrlSecurity::Local
        );
        assert_eq!(
            url_security("http://localhost:8000/", None),
            UrlSecurity::Local
        );
        assert_eq!(
            url_security("http://app.localhost/", None),
            UrlSecurity::Local
        );
        assert_eq!(url_security("http://[::1]:9000/", None), UrlSecurity::Local);
        assert_eq!(
            url_security("http://user@127.0.0.1/", None),
            UrlSecurity::Local
        );
        assert_eq!(
            url_security("http://127.example.org/", None),
            UrlSecurity::Insecure
        );
    }

    #[test]
    fn spec012_other_schemes_are_neutral_and_empty_is_unknown() {
        for url in [
            "about:blank",
            "data:text/html,hi",
            "file:///tmp/a.html",
            "blob:x",
        ] {
            assert_eq!(url_security(url, None), UrlSecurity::Neutral, "{url}");
        }
        assert_eq!(url_security("", None), UrlSecurity::Unknown);
        assert_eq!(url_security("no scheme", None), UrlSecurity::Unknown);
    }
}
