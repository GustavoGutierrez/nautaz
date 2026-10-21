use super::*;

use serde_json::{Map, Value, json};
use url::{Host, Url};

pub const MAX_CRUX_METRICS: usize = 20;
pub const MAX_CRUX_HISTOGRAM_BUCKETS: usize = 20;
pub const MAX_CRUX_PERCENTILES: usize = 8;
pub const MAX_CRUX_RESPONSE_BYTES: u64 = 256 * 1024;
pub const MAX_CRUX_TARGET_BYTES: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormFactor {
    #[default]
    Phone,
    Desktop,
    Tablet,
}
impl FormFactor {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.trim().to_ascii_uppercase().as_str() {
            "" | "PHONE" => Ok(Self::Phone),
            "DESKTOP" => Ok(Self::Desktop),
            "TABLET" => Ok(Self::Tablet),
            _ => Err(CommandError::invalid_argument(
                "formFactor must be PHONE, DESKTOP or TABLET",
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Phone => "PHONE",
            Self::Desktop => "DESKTOP",
            Self::Tablet => "TABLET",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CruxTarget {
    Url(String),
    Origin(String),
}
impl CruxTarget {
    fn kind(&self) -> &'static str {
        match self {
            Self::Url(_) => "url",
            Self::Origin(_) => "origin",
        }
    }
    fn value(&self) -> &str {
        match self {
            Self::Url(value) | Self::Origin(value) => value,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CruxRequest {
    pub target: CruxTarget,
    pub form_factor: FormFactor,
    pub metrics: Vec<String>,
}

impl CruxRequest {
    pub fn new(
        url: Option<String>,
        origin: Option<String>,
        form_factor: &str,
        metrics: Vec<String>,
        allow_internal: bool,
    ) -> Result<Self, CommandError> {
        let target = match (url, origin) {
            (Some(url), None) => {
                CruxTarget::Url(validate_target(&url, TargetKind::Url, allow_internal)?)
            }
            (None, Some(origin)) => CruxTarget::Origin(validate_target(
                &origin,
                TargetKind::Origin,
                allow_internal,
            )?),
            (None, None) => {
                return Err(CommandError::invalid_argument(
                    "crux requires exactly one of url or origin",
                ));
            }
            (Some(_), Some(_)) => {
                return Err(CommandError::invalid_argument(
                    "crux requires exactly one of url or origin",
                ));
            }
        };
        Ok(Self {
            target,
            form_factor: FormFactor::parse(form_factor)?,
            metrics: validate_metrics(metrics)?,
        })
    }

    pub fn body(&self) -> Value {
        let mut body = Map::new();
        body.insert(
            self.target.kind().into(),
            Value::String(self.target.value().into()),
        );
        body.insert(
            "formFactor".into(),
            Value::String(self.form_factor.as_str().into()),
        );
        if !self.metrics.is_empty() {
            body.insert("metrics".into(), json!(self.metrics));
        }
        Value::Object(body)
    }

    pub fn cache_key(&self, endpoint: &str) -> String {
        format!(
            "{endpoint}\n{}\n{}\n{}\n{}",
            self.target.kind(),
            self.target.value(),
            self.form_factor.as_str(),
            self.metrics.join(",")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Url,
    Origin,
}

fn validate_target(
    raw: &str,
    kind: TargetKind,
    allow_internal: bool,
) -> Result<String, CommandError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_CRUX_TARGET_BYTES {
        return Err(CommandError::invalid_argument(
            "CrUX target must be a non-empty HTTP(S) URL or origin",
        ));
    }
    let parsed = Url::parse(raw)
        .map_err(|_| CommandError::invalid_argument("CrUX target is not a valid URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(internal_guard());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CommandError::invalid_argument(
            "CrUX target must not include credentials",
        ));
    }
    let Some(host) = parsed.host() else {
        return Err(CommandError::invalid_argument(
            "CrUX target must include a host",
        ));
    };
    if kind == TargetKind::Origin
        && (parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some())
    {
        return Err(CommandError::invalid_argument(
            "origin must not include a path, query or fragment",
        ));
    }
    if !allow_internal && host_is_internal(host) {
        return Err(internal_guard());
    }
    if kind == TargetKind::Origin {
        Ok(parsed.origin().ascii_serialization())
    } else {
        Ok(raw.to_string())
    }
}

fn internal_guard() -> CommandError {
    CommandError::new(
        "CRUX_INTERNAL_URL",
        "internal or non-HTTP(S) targets are rejected; set allowInternal:true only if you accept sending the URL to Google",
    )
}

fn host_is_internal(host: Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain == "localhost"
                || domain.ends_with(".localhost")
                || domain == "local"
                || domain.ends_with(".local")
        }
        Host::Ipv4(ip) => ipv4_is_internal(ip),
        Host::Ipv6(ip) => ipv6_is_internal(ip),
    }
}

fn ipv4_is_internal(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || octets[0] == 0
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
}

fn ipv6_is_internal(ip: std::net::Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return ipv4_is_internal(mapped);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
}

fn validate_metrics(metrics: Vec<String>) -> Result<Vec<String>, CommandError> {
    if metrics.len() > MAX_CRUX_METRICS {
        return Err(CommandError::invalid_argument(format!(
            "metrics must contain at most {MAX_CRUX_METRICS} names"
        )));
    }
    let mut result = Vec::new();
    for metric in metrics {
        let metric = metric.trim().to_ascii_lowercase();
        if metric.is_empty()
            || metric.len() > 64
            || !metric.chars().all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
            })
            || !metric
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_lowercase())
        {
            return Err(CommandError::invalid_argument(
                "metrics names must be lowercase snake_case identifiers",
            ));
        }
        if !result.contains(&metric) {
            result.push(metric);
        }
    }
    Ok(result)
}
