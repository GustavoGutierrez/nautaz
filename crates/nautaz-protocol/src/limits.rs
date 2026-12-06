pub const MAX_SPACES: usize = 8;
pub const MAX_REQUEST_BYTES: usize = 262_144;
pub const MAX_TEXT_BYTES: usize = 10_000;
pub const MAX_NAVIGATION_EVENTS: usize = 32;
pub const MAX_REDIRECTS: usize = 16;
pub const DEFAULT_SNAPSHOT_LIMIT: u32 = 100;
pub const MAX_SNAPSHOT_LIMIT: u32 = 500;
// Real sites nest interactive content deeply (DuckDuckGo: search box at 13, results at
// 12-14), so the default walks as deep as allowed; a cut is reported as `depthTruncated`.
pub const DEFAULT_SNAPSHOT_DEPTH: u32 = MAX_SNAPSHOT_DEPTH;
pub const MAX_SNAPSHOT_DEPTH: u32 = 32;
pub const MAX_SNAPSHOT_BYTES: usize = 131_072;
/// E1: characters of an editable `value` returned per snapshot node (default/max). Longer
/// values are cut and marked `valueTruncated` with the full `valueLength`.
pub const DEFAULT_SNAPSHOT_VALUE_CHARS: u32 = 500;
pub const MAX_SNAPSHOT_VALUE_CHARS: u32 = 20_000;
/// E1: characters of an accessible `name` per node; longer names are marked `nameTruncated`.
pub const MAX_SNAPSHOT_NAME_CHARS: u32 = 200;
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const MAX_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_POLL_MS: u64 = 100;
pub const MAX_WAIT_CONDITIONS: usize = 8;
/// B05 `networkQuiet`: default/min/max quiet window and tolerated pending requests.
pub const DEFAULT_NETWORK_IDLE_MS: u64 = 500;
pub const MIN_NETWORK_IDLE_MS: u64 = 100;
pub const MAX_NETWORK_IDLE_MS: u64 = 10_000;
pub const MAX_NETWORK_QUIET_INFLIGHT: u32 = 8;
/// Pending requests tracked per space for `networkQuiet` (oldest evicted beyond this).
pub const MAX_TRACKED_INFLIGHT: usize = 256;
pub const DEFAULT_LEASE_TTL_MS: u64 = 30_000;
pub const MAX_LEASE_TTL_MS: u64 = 300_000;
pub const DEFAULT_PLAN_DEADLINE_MS: u64 = 15_000;
pub const MAX_PLAN_DEADLINE_MS: u64 = 120_000;
pub const MAX_PLAN_STEPS: usize = 64;
pub const MAX_PLAN_VARIABLES: usize = 64;
pub const MAX_PLAN_VARIABLE_BYTES: usize = 65_536;
pub const MAX_CAPTURE_SIDE: u32 = 8_192;
pub const MAX_CAPTURE_PIXELS: u64 = 16_777_216;
pub const MAX_RESOURCES: usize = 2_000;
pub const MAX_CONSOLE_MESSAGES: usize = 500;
pub const MAX_CONSOLE_MESSAGE_BYTES: usize = 2_000;
pub const MAX_CONSENT_EVENTS: usize = 32;
pub const MAX_PAGE_EVENTS: usize = 32;
pub const MAX_DIALOG_MESSAGE_BYTES: usize = 2_000;
pub const DEFAULT_DIALOG_TIMEOUT_MS: u64 = 30_000;
pub const MAX_DIALOG_TIMEOUT_MS: u64 = 300_000;
pub const DEFAULT_METRICS_LIMIT: u32 = 100;
pub const MAX_METRICS_LIMIT: u32 = 500;
pub const DEFAULT_RESOURCE_LIMIT: u32 = 100;
pub const MAX_RESOURCE_LIMIT: u32 = 500;
pub const MAX_RESOURCE_REDIRECTS: usize = 16;
pub const MAX_RESOURCE_URL_BYTES: usize = 4_096;
pub const MAX_RESOURCE_HEADER_BYTES: usize = 1_024;
pub const DEFAULT_DOWNLOAD_MAX_BYTES: u64 = 50 * 1024 * 1024;
pub const DEFAULT_DOWNLOAD_QUOTA_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_DOWNLOAD_BYTES_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_DOWNLOAD_RECORDS: usize = 32;
pub const MAX_DOWNLOAD_NAME_BYTES: usize = 120;
pub const MAX_UPLOAD_FILES: usize = 8;
pub const MAX_UPLOAD_PATH_BYTES: usize = 4_096;
/// Default upload limits (configurable, see `UploadLimits`); a guardrail only: CEF
/// streams the files from disk.
pub const MAX_UPLOAD_FILE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_UPLOAD_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;
