//! Spec 044-A (E01–E02): portable evidence report `nautaz.report/v1`.
//!
//! Pure logic only. The engine reads the files (frames, `expect` diffs, brand logos) and
//! hands their bytes and hashes in; everything that decides what a report contains, how it
//! is redacted for sharing, what the export manifest (and its hash) is, and the exact bytes
//! of the HTML/ZIP lives here, so it is tested without a browser.
//!
//! - `model`: report view from an evidence timeline, share profile, export options and
//!   the manifest the preview and the final export both consume.
//! - `template`: tiny named-placeholder renderer (escape by default).
//! - `i18n`: report chrome strings per locale (exhaustive `match`).
//! - `brand`: Nautaz default and company brand (`nautaz.report-brand/v1`).
//! - `brand_store`: saved named brands and the default (`nautaz.report-brands/v1`).
//! - `render`: the HTML from the versioned templates under `report/templates/`.
//! - `vocab`: the one status/severity contract and its mappings (CTRF, SARIF, Allure).
//! - `ctrf`: CTRF 0.3.0 JSON from the same report view.
//! - `charts`: deterministic inline SVG charts.
//! - `diagnostics`: spec 044-C waterfall, step correlation, lab series and run comparison.
//! - `sarif`: spec 044-C SARIF 2.1.0 log of the findings.
//! - `playwright`: spec 050 `@playwright/test` file from a promoted case.
//! - `zip`: minimal stored ZIP writer with verified flat/relative entry names.

mod brand;
mod brand_store;
mod charts;
mod ctrf;
mod diagnostics;
#[cfg(test)]
mod fixture;
mod i18n;
mod model;
mod playwright;
mod promote;
mod render;
mod sarif;
mod template;
mod vocab;
mod zip;

pub use brand::*;
pub use brand_store::*;
pub use charts::*;
pub use ctrf::*;
pub use diagnostics::*;
pub use i18n::*;
pub use model::*;
pub use playwright::*;
pub use promote::*;
pub use render::*;
pub use sarif::*;
pub use template::*;
pub use vocab::*;
pub use zip::*;

#[cfg(test)]
use super::*;
use sha2::{Digest, Sha256};

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Standard base64 (with padding) of `bytes`.
pub fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// `sha256-<base64>` source expression of a CSP for an inline script/style.
pub fn csp_sha256(text: &str) -> String {
    format!("sha256-{}", base64_encode(&Sha256::digest(text.as_bytes())))
}

/// Test palette with the Nautaz light roles (the real defaults come from `nautaz-theme`).
#[cfg(test)]
pub(crate) fn brand_fixture() -> ReportPalette {
    ReportPalette {
        primary: Rgb::new(0x23, 0x6F, 0x7A),
        on_primary: Rgb::new(0xF6, 0xF8, 0xF7),
        accent: Rgb::new(0xD6, 0xAE, 0x60),
        text: Rgb::new(0x17, 0x2A, 0x30),
        text_muted: Rgb::new(0x49, 0x63, 0x6C),
        background: Rgb::new(0xF6, 0xF8, 0xF7),
        surface: Rgb::new(0xFF, 0xFF, 0xFF),
        surface_muted: Rgb::new(0xE7, 0xEE, 0xF0),
        border: Rgb::new(0xCB, 0xD7, 0xDB),
        danger: Rgb::new(0xB2, 0x3C, 0x35),
        warning: Rgb::new(0x85, 0x5A, 0x16),
        info: Rgb::new(0x28, 0x5F, 0x99),
        series: Rgb::new(0x10, 0x3E, 0x48),
        pass: Rgb::new(0x23, 0x6F, 0x7A),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e01_hash_helpers_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(base64_encode(b"hi?"), "aGk/");
        // echo -n 'alert(1)' | openssl dgst -sha256 -binary | base64
        assert_eq!(
            csp_sha256("alert(1)"),
            "sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI="
        );
    }
}
