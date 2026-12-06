//! Spec 021: protocol era of each JSON-RPC request (dual-era stdio server).
//!
//! MCP 2026-07-28 ("modern") drops the `initialize` handshake: every request carries its
//! protocol version and client capabilities in `params._meta`
//! (`io.modelcontextprotocol/protocolVersion`, `io.modelcontextprotocol/clientCapabilities`).
//! 2025-11-25 ("legacy") clients open with `initialize`. A dual-era server picks the era per
//! request from how the client speaks (basic/versioning, "Backward Compatibility").

use serde_json::{Value, json};

/// Legacy revision: `initialize` handshake.
pub const LEGACY_VERSION: &str = "2025-11-25";
/// Modern revision: per-request `_meta`, `server/discover`, no handshake.
pub const MODERN_VERSION: &str = "2026-07-28";
/// Every version this server speaks, newest first (`supportedVersions` / `-32022` data).
pub const SUPPORTED_VERSIONS: [&str; 2] = [MODERN_VERSION, LEGACY_VERSION];

pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// JSON-RPC `-32602` Invalid params.
pub const INVALID_PARAMS: i64 = -32602;
/// MCP 2026-07-28 `UnsupportedProtocolVersionError`.
pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Era {
    /// 2025-11-25 semantics (also requests without `_meta` version, as before spec 021).
    Legacy,
    /// 2026-07-28 semantics: `resultType`, caching hints, `server/discover`.
    Modern,
}

/// A JSON-RPC error produced while classifying a request.
#[derive(Debug, Clone, PartialEq)]
pub struct EraError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

/// Decide the era of one request from its method and `params`.
///
/// - `_meta` protocol version `2026-07-28` → modern; it must also carry
///   `clientCapabilities` (an object), else `-32602`.
/// - `_meta` protocol version `2025-11-25` → legacy semantics.
/// - any other `_meta` protocol version → `-32022` with `{supported, requested}`.
/// - no `_meta` protocol version → legacy (the 2025-11-25 flow), except `server/discover`,
///   which only exists in the modern revision and then is malformed (`-32602`).
pub fn classify(method: &str, params: Option<&Value>) -> Result<Era, EraError> {
    let meta = params.and_then(|params| params.get("_meta"));
    let Some(version) = meta.and_then(|meta| meta.get(META_PROTOCOL_VERSION)) else {
        if method == "server/discover" {
            return Err(invalid_params(format!(
                "Invalid params: server/discover requires _meta[\"{META_PROTOCOL_VERSION}\"]"
            )));
        }
        return Ok(Era::Legacy);
    };
    let Some(version) = version.as_str() else {
        return Err(invalid_params(format!(
            "Invalid params: _meta[\"{META_PROTOCOL_VERSION}\"] must be a string"
        )));
    };
    match version {
        MODERN_VERSION => {
            if !meta
                .and_then(|meta| meta.get(META_CLIENT_CAPABILITIES))
                .is_some_and(Value::is_object)
            {
                return Err(invalid_params(format!(
                    "Invalid params: _meta[\"{META_CLIENT_CAPABILITIES}\"] (object) is required"
                )));
            }
            Ok(Era::Modern)
        }
        LEGACY_VERSION => Ok(Era::Legacy),
        other => Err(unsupported_version(other)),
    }
}

fn invalid_params(message: String) -> EraError {
    EraError {
        code: INVALID_PARAMS,
        message,
        data: None,
    }
}

/// `-32022` error body for an unsupported requested version.
pub fn unsupported_version(requested: &str) -> EraError {
    EraError {
        code: UNSUPPORTED_PROTOCOL_VERSION,
        message: "Unsupported protocol version".into(),
        data: Some(json!({"supported": SUPPORTED_VERSIONS, "requested": requested})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(version: Value, capabilities: Option<Value>) -> Value {
        let mut meta = json!({ META_PROTOCOL_VERSION: version });
        if let Some(capabilities) = capabilities {
            meta[META_CLIENT_CAPABILITIES] = capabilities;
        }
        json!({"_meta": meta})
    }

    #[test]
    fn s021_r1_modern_meta_selects_modern_era() {
        let params = meta(json!(MODERN_VERSION), Some(json!({})));
        assert_eq!(classify("tools/list", Some(&params)), Ok(Era::Modern));
        assert_eq!(classify("server/discover", Some(&params)), Ok(Era::Modern));
        assert_eq!(classify("tools/call", Some(&params)), Ok(Era::Modern));
    }

    #[test]
    fn s021_r5_requests_without_meta_version_stay_legacy() {
        assert_eq!(classify("tools/list", None), Ok(Era::Legacy));
        assert_eq!(
            classify("tools/call", Some(&json!({"name": "workspace"}))),
            Ok(Era::Legacy)
        );
        assert_eq!(
            classify("tools/list", Some(&json!({"_meta": {"progressToken": 1}}))),
            Ok(Era::Legacy)
        );
        let legacy = meta(json!(LEGACY_VERSION), None);
        assert_eq!(classify("tools/list", Some(&legacy)), Ok(Era::Legacy));
    }

    #[test]
    fn s021_r3_unknown_version_is_unsupported_with_supported_list() {
        let params = meta(json!("1900-01-01"), Some(json!({})));
        let error = classify("tools/list", Some(&params)).unwrap_err();
        assert_eq!(error.code, -32022);
        assert_eq!(error.message, "Unsupported protocol version");
        assert_eq!(
            error.data,
            Some(json!({"supported": ["2026-07-28", "2025-11-25"], "requested": "1900-01-01"}))
        );
    }

    #[test]
    fn s021_r4_malformed_modern_requests_are_invalid_params() {
        // Modern version without the required clientCapabilities.
        let missing = meta(json!(MODERN_VERSION), None);
        assert_eq!(
            classify("tools/list", Some(&missing)).unwrap_err().code,
            -32602
        );
        // clientCapabilities must be an object.
        let wrong = meta(json!(MODERN_VERSION), Some(json!("all")));
        assert_eq!(
            classify("tools/list", Some(&wrong)).unwrap_err().code,
            -32602
        );
        // The version must be a string.
        let number = meta(json!(20260728), Some(json!({})));
        assert_eq!(
            classify("tools/list", Some(&number)).unwrap_err().code,
            -32602
        );
        // server/discover only exists in the modern revision: it needs the _meta version.
        assert_eq!(classify("server/discover", None).unwrap_err().code, -32602);
        assert_eq!(
            classify("server/discover", Some(&json!({})))
                .unwrap_err()
                .code,
            -32602
        );
    }
}
