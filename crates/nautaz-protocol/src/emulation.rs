use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const EMULATION_FIELDS: [&str; 7] = [
    "dpr",
    "userAgent",
    "acceptLanguage",
    "timezone",
    "colorScheme",
    "reducedMotion",
    "touch",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmulationState {
    #[serde(default)]
    pub dpr: Option<f64>,
    #[serde(rename = "userAgent", default)]
    pub user_agent: Option<String>,
    #[serde(rename = "acceptLanguage", default)]
    pub accept_language: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(rename = "colorScheme", default)]
    pub color_scheme: Option<String>,
    #[serde(rename = "reducedMotion", default)]
    pub reduced_motion: Option<String>,
    #[serde(default)]
    pub touch: Option<bool>,
    /// Spec 026: network conditions (`null` = real network).
    #[serde(default)]
    pub network: Option<NetworkEmulation>,
    /// Spec 026: CPU slowdown factor (`null` = real speed).
    #[serde(rename = "cpuThrottling", default)]
    pub cpu_throttling: Option<f64>,
    /// Spec 026: the location the page sees (never the real one).
    #[serde(default)]
    pub geolocation: Option<Geolocation>,
    /// Spec 026: per-space permission decisions (absent = `deny`).
    #[serde(default)]
    pub permissions: Option<BTreeMap<String, PermissionSetting>>,
}
impl EmulationState {
    pub fn is_empty(&self) -> bool {
        self.present_fields().is_empty()
    }
    pub fn present_fields(&self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if self.dpr.is_some() {
            fields.push("dpr");
        }
        if self.user_agent.is_some() {
            fields.push("userAgent");
        }
        if self.accept_language.is_some() {
            fields.push("acceptLanguage");
        }
        if self.timezone.is_some() {
            fields.push("timezone");
        }
        if self.color_scheme.is_some() {
            fields.push("colorScheme");
        }
        if self.reduced_motion.is_some() {
            fields.push("reducedMotion");
        }
        if self.touch.is_some() {
            fields.push("touch");
        }
        if self.network.is_some() {
            fields.push("network");
        }
        if self.cpu_throttling.is_some() {
            fields.push("cpuThrottling");
        }
        if self.geolocation.is_some() {
            fields.push("geolocation");
        }
        if self.permissions.is_some() {
            fields.push("permissions");
        }
        fields
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn validate_emulation_patch(patch: &EmulationState, reset: bool) -> Result<(), CommandError> {
    let fields = patch.present_fields();
    if reset && !fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "reset cannot be combined with emulation fields",
        ));
    }
    if !reset && fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "emulation requires at least one field or reset:true",
        ));
    }
    if let Some(dpr) = patch.dpr
        && (!dpr.is_finite() || !(0.5..=4.0).contains(&dpr))
    {
        return Err(CommandError::invalid_emulation(
            "dpr must be finite and in 0.5..=4.0",
        ));
    }
    if let Some(user_agent) = patch.user_agent.as_deref()
        && (user_agent.is_empty()
            || user_agent.len() > 1024
            || user_agent.chars().any(char::is_control))
    {
        return Err(CommandError::invalid_emulation(
            "userAgent must be 1..=1024 bytes without control characters",
        ));
    }
    if let Some(language) = patch.accept_language.as_deref()
        && (language.trim().is_empty() || language.len() > 200)
    {
        return Err(CommandError::invalid_emulation(
            "acceptLanguage must be 1..=200 bytes",
        ));
    }
    if let Some(timezone) = patch.timezone.as_deref()
        && (timezone.trim().is_empty() || timezone.len() > 100)
    {
        return Err(CommandError::invalid_emulation(
            "timezone must be 1..=100 bytes",
        ));
    }
    if let Some(scheme) = patch.color_scheme.as_deref()
        && scheme != "light"
        && scheme != "dark"
    {
        return Err(CommandError::invalid_emulation(
            "colorScheme must be light or dark",
        ));
    }
    if let Some(motion) = patch.reduced_motion.as_deref()
        && motion != "reduce"
        && motion != "no-preference"
    {
        return Err(CommandError::invalid_emulation(
            "reducedMotion must be reduce or no-preference",
        ));
    }
    Ok(())
}

pub fn merge_emulation(state: &mut EmulationState, patch: &EmulationState) {
    if patch.dpr.is_some() {
        state.dpr = patch.dpr;
    }
    if patch.user_agent.is_some() {
        state.user_agent = patch.user_agent.clone();
    }
    if patch.accept_language.is_some() {
        state.accept_language = patch.accept_language.clone();
    }
    if patch.timezone.is_some() {
        state.timezone = patch.timezone.clone();
    }
    if patch.color_scheme.is_some() {
        state.color_scheme = patch.color_scheme.clone();
    }
    if patch.reduced_motion.is_some() {
        state.reduced_motion = patch.reduced_motion.clone();
    }
    if patch.touch.is_some() {
        state.touch = patch.touch;
    }
}

// ---------------------------------------------------------------------------------------
// Spec 026: network, CPU, geolocation and permissions.
// ---------------------------------------------------------------------------------------

/// Spec 026 `emulation` fields beyond F29.
pub const ENVIRONMENT_FIELDS: [&str; 4] =
    ["network", "cpuThrottling", "geolocation", "permissions"];
/// Named network profiles (ours, documented; not third-party presets).
pub const NETWORK_PROFILES: [&str; 4] = ["offline", "slow3g", "fast3g", "none"];
/// Permissions an agent may decide per space.
pub const EMULATION_PERMISSIONS: [&str; 5] = [
    "geolocation",
    "notifications",
    "camera",
    "microphone",
    "clipboard",
];
pub const MAX_CPU_THROTTLING: f64 = 20.0;
pub const MAX_NETWORK_LATENCY_MS: u32 = 60_000;
pub const MAX_NETWORK_KBPS: u32 = 10_000_000;
/// Accuracy (meters) when a geolocation override omits it.
pub const DEFAULT_GEOLOCATION_ACCURACY: f64 = 50.0;

/// `network` as sent: a profile name or explicit conditions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum NetworkSpec {
    Profile(String),
    Custom(NetworkConditions),
}

/// Explicit network conditions. Kbps are kilobits per second; absent = unlimited.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkConditions {
    #[serde(default)]
    pub offline: Option<bool>,
    #[serde(default)]
    pub latency_ms: Option<u32>,
    #[serde(default)]
    pub download_kbps: Option<u32>,
    #[serde(default)]
    pub upload_kbps: Option<u32>,
}

/// Resolved network emulation kept in the space (and shown in `status.emulation`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkEmulation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub offline: bool,
    pub latency_ms: u32,
    pub download_kbps: Option<u32>,
    pub upload_kbps: Option<u32>,
}
impl NetworkEmulation {
    /// DevTools throughput in bytes per second (`-1` = unlimited).
    pub fn download_bytes_per_sec(&self) -> f64 {
        kbps_to_bytes(self.download_kbps)
    }
    pub fn upload_bytes_per_sec(&self) -> f64 {
        kbps_to_bytes(self.upload_kbps)
    }
}
fn kbps_to_bytes(kbps: Option<u32>) -> f64 {
    kbps.map_or(-1.0, |kbps| f64::from(kbps) * 1000.0 / 8.0)
}

/// A location set by the agent. Nautaz never reads or exposes the real one.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Geolocation {
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub accuracy: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PermissionSetting {
    Grant,
    Deny,
}

/// The spec 026 part of an `emulation` command, as sent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnvironmentPatch {
    pub network: Option<NetworkSpec>,
    pub cpu_throttling: Option<f64>,
    pub geolocation: Option<Geolocation>,
    pub permissions: Option<BTreeMap<String, String>>,
}
impl EnvironmentPatch {
    pub fn is_empty(&self) -> bool {
        self.network.is_none()
            && self.cpu_throttling.is_none()
            && self.geolocation.is_none()
            && self.permissions.is_none()
    }
}

/// A validated [`EnvironmentPatch`]. `network: Some(None)` clears network emulation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedEnvironment {
    pub network: Option<Option<NetworkEmulation>>,
    pub cpu_throttling: Option<f64>,
    pub geolocation: Option<Geolocation>,
    pub permissions: Option<BTreeMap<String, PermissionSetting>>,
}

/// Resolve a profile name or explicit conditions. `None` = `"none"` (real network).
pub fn resolve_network(spec: &NetworkSpec) -> Result<Option<NetworkEmulation>, CommandError> {
    let conditions = match spec {
        NetworkSpec::Profile(name) => {
            let (offline, latency_ms, download, upload) = match name.as_str() {
                "none" => return Ok(None),
                "offline" => (true, 0, None, None),
                "slow3g" => (false, 400, Some(400), Some(400)),
                "fast3g" => (false, 150, Some(1600), Some(750)),
                other => {
                    return Err(CommandError::invalid_emulation(format!(
                        "network must be one of {} or an object, got {other:?}",
                        NETWORK_PROFILES.join(", ")
                    )));
                }
            };
            return Ok(Some(NetworkEmulation {
                profile: Some(name.clone()),
                offline,
                latency_ms,
                download_kbps: download,
                upload_kbps: upload,
            }));
        }
        NetworkSpec::Custom(conditions) => conditions,
    };
    if conditions == &NetworkConditions::default() {
        return Err(CommandError::invalid_emulation(
            "network needs offline, latencyMs, downloadKbps or uploadKbps (or a profile)",
        ));
    }
    let latency_ms = conditions.latency_ms.unwrap_or(0);
    if latency_ms > MAX_NETWORK_LATENCY_MS {
        return Err(CommandError::invalid_emulation(format!(
            "network latencyMs must be 0..={MAX_NETWORK_LATENCY_MS}"
        )));
    }
    for kbps in [conditions.download_kbps, conditions.upload_kbps]
        .into_iter()
        .flatten()
    {
        if !(1..=MAX_NETWORK_KBPS).contains(&kbps) {
            return Err(CommandError::invalid_emulation(format!(
                "network downloadKbps/uploadKbps must be 1..={MAX_NETWORK_KBPS} (omit for unlimited)"
            )));
        }
    }
    Ok(Some(NetworkEmulation {
        profile: None,
        offline: conditions.offline.unwrap_or(false),
        latency_ms,
        download_kbps: conditions.download_kbps,
        upload_kbps: conditions.upload_kbps,
    }))
}

fn validate_environment(
    environment: &EnvironmentPatch,
) -> Result<ResolvedEnvironment, CommandError> {
    let network = environment
        .network
        .as_ref()
        .map(resolve_network)
        .transpose()?;
    if let Some(rate) = environment.cpu_throttling
        && (!rate.is_finite() || !(1.0..=MAX_CPU_THROTTLING).contains(&rate))
    {
        return Err(CommandError::invalid_emulation(format!(
            "cpuThrottling must be finite and in 1..={MAX_CPU_THROTTLING} (1 = real speed)"
        )));
    }
    let geolocation = match environment.geolocation {
        Some(location) => {
            let accuracy = location.accuracy.unwrap_or(DEFAULT_GEOLOCATION_ACCURACY);
            if !location.latitude.is_finite() || !(-90.0..=90.0).contains(&location.latitude) {
                return Err(CommandError::invalid_emulation(
                    "geolocation latitude must be in -90..=90",
                ));
            }
            if !location.longitude.is_finite() || !(-180.0..=180.0).contains(&location.longitude) {
                return Err(CommandError::invalid_emulation(
                    "geolocation longitude must be in -180..=180",
                ));
            }
            if !accuracy.is_finite() || accuracy <= 0.0 {
                return Err(CommandError::invalid_emulation(
                    "geolocation accuracy must be > 0 meters",
                ));
            }
            Some(Geolocation {
                accuracy: Some(accuracy),
                ..location
            })
        }
        None => None,
    };
    let permissions = match &environment.permissions {
        Some(map) => {
            if map.is_empty() {
                return Err(CommandError::invalid_emulation(
                    "permissions needs at least one entry",
                ));
            }
            let mut resolved = BTreeMap::new();
            for (name, value) in map {
                if !EMULATION_PERMISSIONS.contains(&name.as_str()) {
                    return Err(CommandError::invalid_emulation(format!(
                        "unknown permission {name:?}; supported: {}",
                        EMULATION_PERMISSIONS.join(", ")
                    )));
                }
                let setting = match value.as_str() {
                    "grant" => PermissionSetting::Grant,
                    "deny" => PermissionSetting::Deny,
                    other => {
                        return Err(CommandError::invalid_emulation(format!(
                            "permission {name:?} must be grant or deny, got {other:?}"
                        )));
                    }
                };
                resolved.insert(name.clone(), setting);
            }
            Some(resolved)
        }
        None => None,
    };
    Ok(ResolvedEnvironment {
        network,
        cpu_throttling: environment.cpu_throttling,
        geolocation,
        permissions,
    })
}

/// Validate the whole `emulation` request (F29 fields + spec 026 fields).
pub fn validate_emulation_request(
    patch: &EmulationState,
    environment: &EnvironmentPatch,
    reset: bool,
) -> Result<ResolvedEnvironment, CommandError> {
    if environment.is_empty() {
        validate_emulation_patch(patch, reset)?;
        return Ok(ResolvedEnvironment::default());
    }
    if reset {
        return Err(CommandError::invalid_emulation(
            "reset cannot be combined with emulation fields",
        ));
    }
    if !patch.present_fields().is_empty() {
        validate_emulation_patch(patch, false)?;
    }
    validate_environment(environment)
}

/// A page only gets coordinates the agent set: geolocation needs
/// `permissions.geolocation:"grant"` and a grant needs coordinates (after the merge).
pub fn check_geolocation_grant(
    state: &EmulationState,
    resolved: &ResolvedEnvironment,
) -> Result<(), CommandError> {
    let mut merged = state.clone();
    merge_environment(&mut merged, resolved);
    let coordinates = merged.geolocation.is_some();
    let granted = permission_setting(&merged, "geolocation") == PermissionSetting::Grant;
    match (coordinates, granted) {
        (true, false) => Err(CommandError::invalid_emulation(
            "geolocation requires permissions.geolocation:\"grant\" (same request or earlier)",
        )),
        (false, true) => Err(CommandError::invalid_emulation(
            "permissions.geolocation:\"grant\" requires geolocation coordinates: Nautaz never exposes the real location",
        )),
        _ => Ok(()),
    }
}

/// Apply a validated spec 026 patch to the space state.
pub fn merge_environment(state: &mut EmulationState, resolved: &ResolvedEnvironment) {
    if let Some(network) = &resolved.network {
        state.network = network.clone();
    }
    if let Some(rate) = resolved.cpu_throttling {
        state.cpu_throttling = (rate > 1.0).then_some(rate);
    }
    if let Some(location) = resolved.geolocation {
        state.geolocation = Some(location);
    }
    if let Some(permissions) = &resolved.permissions {
        let merged = state.permissions.get_or_insert_with(BTreeMap::new);
        for (name, setting) in permissions {
            merged.insert(name.clone(), *setting);
        }
    }
}

/// Network or CPU emulation is active: timings are not real (`metrics`/`trace`).
pub fn emulation_throttled(state: &EmulationState) -> bool {
    state.network.is_some() || state.cpu_throttling.is_some_and(|rate| rate > 1.0)
}

/// The setting for one permission (`deny` unless granted).
pub fn permission_setting(state: &EmulationState, name: &str) -> PermissionSetting {
    state
        .permissions
        .as_ref()
        .and_then(|map| map.get(name).copied())
        .unwrap_or(PermissionSetting::Deny)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(value: serde_json::Value) -> EnvironmentPatch {
        let network = value
            .get("network")
            .map(|v| serde_json::from_value(v.clone()).unwrap());
        EnvironmentPatch {
            network,
            cpu_throttling: value.get("cpuThrottling").and_then(|v| v.as_f64()),
            geolocation: value
                .get("geolocation")
                .map(|v| serde_json::from_value(v.clone()).unwrap()),
            permissions: value
                .get("permissions")
                .map(|v| serde_json::from_value(v.clone()).unwrap()),
        }
    }
    fn validate(value: serde_json::Value) -> Result<ResolvedEnvironment, CommandError> {
        validate_emulation_request(&EmulationState::default(), &env(value), false)
    }

    #[test]
    fn s026_emulation_network_profiles_and_bounds() {
        let offline = resolve_network(&NetworkSpec::Profile("offline".into()))
            .unwrap()
            .unwrap();
        assert!(offline.offline);
        assert_eq!(offline.profile.as_deref(), Some("offline"));
        let slow = resolve_network(&NetworkSpec::Profile("slow3g".into()))
            .unwrap()
            .unwrap();
        let fast = resolve_network(&NetworkSpec::Profile("fast3g".into()))
            .unwrap()
            .unwrap();
        assert!(!slow.offline && slow.latency_ms > fast.latency_ms);
        assert!(slow.download_kbps.unwrap() < fast.download_kbps.unwrap());
        assert_eq!(fast.download_kbps, Some(1600));
        assert_eq!(fast.download_bytes_per_sec(), 200_000.0);
        assert_eq!(
            resolve_network(&NetworkSpec::Profile("none".into())).unwrap(),
            None
        );
        assert!(resolve_network(&NetworkSpec::Profile("gprs".into())).is_err());
        // Explicit conditions; absent throughput = unlimited (-1 for DevTools).
        let custom =
            validate(json!({"network":{"latencyMs":150,"downloadKbps":1600,"uploadKbps":750}}))
                .unwrap()
                .network
                .unwrap()
                .unwrap();
        assert_eq!(custom.latency_ms, 150);
        assert!(!custom.offline && custom.profile.is_none());
        let latency_only = validate(json!({"network":{"latencyMs":20}}))
            .unwrap()
            .network
            .unwrap()
            .unwrap();
        assert_eq!(latency_only.download_bytes_per_sec(), -1.0);
        // Bounds.
        for bad in [
            json!({"network":{}}),
            json!({"network":{"latencyMs":60001}}),
            json!({"network":{"downloadKbps":0}}),
            json!({"network":{"uploadKbps":10000001}}),
            json!({"cpuThrottling":0.5}),
            json!({"cpuThrottling":21}),
            json!({"cpuThrottling":f64::NAN}),
        ] {
            assert_eq!(
                validate(bad.clone()).unwrap_err().code,
                "INVALID_EMULATION",
                "{bad}"
            );
        }
        assert!(serde_json::from_value::<NetworkSpec>(json!({"latencyMs":1,"bogus":2})).is_err());
        assert_eq!(
            validate(json!({"cpuThrottling":4})).unwrap().cpu_throttling,
            Some(4.0)
        );
        // Spec 026 fields count as fields: reset cannot be combined with them.
        assert_eq!(
            validate_emulation_request(
                &EmulationState::default(),
                &env(json!({"cpuThrottling":2})),
                true
            )
            .unwrap_err()
            .code,
            "INVALID_EMULATION"
        );
        // An empty request is still refused; reset alone is fine.
        assert!(
            validate_emulation_request(
                &EmulationState::default(),
                &EnvironmentPatch::default(),
                false
            )
            .is_err()
        );
        assert!(
            validate_emulation_request(
                &EmulationState::default(),
                &EnvironmentPatch::default(),
                true
            )
            .is_ok()
        );
        // F29 fields keep their own validation next to the new ones.
        let dpr = EmulationState {
            dpr: Some(9.0),
            ..Default::default()
        };
        assert!(validate_emulation_request(&dpr, &env(json!({"cpuThrottling":2})), false).is_err());
        // Merge, throttled flag and `none`.
        let mut state = EmulationState::default();
        assert!(!emulation_throttled(&state));
        merge_environment(&mut state, &validate(json!({"network":"slow3g"})).unwrap());
        assert!(emulation_throttled(&state));
        assert_eq!(state.present_fields(), vec!["network"]);
        merge_environment(&mut state, &validate(json!({"network":"none"})).unwrap());
        assert!(state.network.is_none() && !emulation_throttled(&state));
        merge_environment(&mut state, &validate(json!({"cpuThrottling":1})).unwrap());
        assert!(!emulation_throttled(&state), "rate 1 is real speed");
        merge_environment(&mut state, &validate(json!({"cpuThrottling":4})).unwrap());
        assert!(emulation_throttled(&state));
        let shown = serde_json::to_value(&state).unwrap();
        assert_eq!(shown["cpuThrottling"], 4.0);
        state.reset();
        assert_eq!(state, EmulationState::default());
    }

    #[test]
    fn s026_permissions_validation_and_geolocation_requires_grant() {
        // Geolocation bounds: lat [-90,90], lon [-180,180], accuracy > 0.
        let tokyo = json!({"geolocation":{"latitude":35.6762,"longitude":139.6503},"permissions":{"geolocation":"grant"}});
        let resolved = validate(tokyo).unwrap();
        assert_eq!(
            resolved.geolocation.unwrap().accuracy,
            Some(DEFAULT_GEOLOCATION_ACCURACY)
        );
        for edge in [(-90.0, -180.0), (90.0, 180.0), (0.0, 0.0)] {
            assert!(validate(json!({"geolocation":{"latitude":edge.0,"longitude":edge.1,"accuracy":1},"permissions":{"geolocation":"grant"}})).is_ok());
        }
        for bad in [
            json!({"latitude":90.01,"longitude":0}),
            json!({"latitude":-90.01,"longitude":0}),
            json!({"latitude":0,"longitude":180.5}),
            json!({"latitude":0,"longitude":-181}),
            json!({"latitude":0,"longitude":0,"accuracy":0}),
            json!({"latitude":0,"longitude":0,"accuracy":-5}),
        ] {
            let request = json!({"geolocation":bad,"permissions":{"geolocation":"grant"}});
            assert_eq!(
                validate(request.clone()).unwrap_err().code,
                "INVALID_EMULATION",
                "{request}"
            );
        }
        assert!(
            serde_json::from_value::<Geolocation>(json!({"latitude":1,"longitude":2,"alt":3}))
                .is_err()
        );
        // Permissions: known names, grant|deny, non-empty.
        for bad in [
            json!({"permissions":{}}),
            json!({"permissions":{"usb":"grant"}}),
            json!({"permissions":{"camera":"allow"}}),
        ] {
            assert_eq!(
                validate(bad.clone()).unwrap_err().code,
                "INVALID_EMULATION",
                "{bad}"
            );
        }
        let camera =
            validate(json!({"permissions":{"camera":"grant","notifications":"deny"}})).unwrap();
        assert_eq!(
            camera.permissions.as_ref().unwrap()["camera"],
            PermissionSetting::Grant
        );
        // Geolocation requires the grant (same patch or already in the state)...
        let state = EmulationState::default();
        let coords_only = validate(json!({"geolocation":{"latitude":1,"longitude":2}})).unwrap();
        assert_eq!(
            check_geolocation_grant(&state, &coords_only)
                .unwrap_err()
                .code,
            "INVALID_EMULATION"
        );
        // ...and a grant requires coordinates: never the real location.
        let grant_only = validate(json!({"permissions":{"geolocation":"grant"}})).unwrap();
        assert_eq!(
            check_geolocation_grant(&state, &grant_only)
                .unwrap_err()
                .code,
            "INVALID_EMULATION"
        );
        let both = validate(json!({"geolocation":{"latitude":1,"longitude":2},"permissions":{"geolocation":"grant"}})).unwrap();
        check_geolocation_grant(&state, &both).unwrap();
        let mut granted = EmulationState::default();
        merge_environment(&mut granted, &both);
        assert_eq!(
            permission_setting(&granted, "geolocation"),
            PermissionSetting::Grant
        );
        assert_eq!(
            permission_setting(&granted, "camera"),
            PermissionSetting::Deny
        );
        assert_eq!(
            permission_setting(&EmulationState::default(), "geolocation"),
            PermissionSetting::Deny
        );
        // Moving to another city later needs no new grant.
        let move_to =
            validate(json!({"geolocation":{"latitude":40.4168,"longitude":-3.7038}})).unwrap();
        check_geolocation_grant(&granted, &move_to).unwrap();
        // Denying geolocation while coordinates stay set is refused (ambiguous intent).
        let deny = validate(json!({"permissions":{"geolocation":"deny"}})).unwrap();
        assert_eq!(
            check_geolocation_grant(&granted, &deny).unwrap_err().code,
            "INVALID_EMULATION"
        );
        // Permission patches merge key by key.
        merge_environment(
            &mut granted,
            &validate(json!({"permissions":{"notifications":"grant"}})).unwrap(),
        );
        assert_eq!(
            permission_setting(&granted, "geolocation"),
            PermissionSetting::Grant
        );
        assert_eq!(
            permission_setting(&granted, "notifications"),
            PermissionSetting::Grant
        );
    }
}
