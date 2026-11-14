//! F24 cross-origin/OOPIF frames: frame-qualified refs, origin rules, host matching and
//! merge of per-frame snapshot nodes. Pure host-side logic; CEF enumerates the frames and
//! runs the probe inside each cross-origin frame, never across the origin boundary.

use super::*;

use serde_json::Value;

/// Upper bound of cross-origin frames probed by one snapshot.
pub const MAX_PROBED_FRAMES: usize = 16;
/// Upper bound of frames listed by `frames` and snapshot metadata.
pub const MAX_LISTED_FRAMES: usize = 64;

fn valid_number(digits: &str, max_len: usize) -> bool {
    !digits.is_empty()
        && digits.len() <= max_len
        && !digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn invalid_reference(reference: &str) -> CommandError {
    CommandError::invalid_argument(format!(
        "invalid ref {reference:?}; expected r<number> or f<frame>:r<number>"
    ))
}

/// Split a ref into its frame number (`None` for the top-level document) and the
/// page-local ref the frame's own probe registry issued.
pub fn parse_reference(reference: &str) -> Result<(Option<u32>, &str), CommandError> {
    let (frame, local) = match reference.strip_prefix('f') {
        Some(rest) => {
            let (number, local) = rest
                .split_once(':')
                .ok_or_else(|| invalid_reference(reference))?;
            if !valid_number(number, 6) {
                return Err(invalid_reference(reference));
            }
            let number: u32 = number.parse().map_err(|_| invalid_reference(reference))?;
            (Some(number), local)
        }
        None => (None, reference),
    };
    let digits = local
        .strip_prefix('r')
        .ok_or_else(|| invalid_reference(reference))?;
    if !valid_number(digits, 12) {
        return Err(invalid_reference(reference));
    }
    Ok((frame, local))
}

/// Ref of a node that lives in a cross-origin frame: `f<frame>:r<n>`.
pub fn frame_reference(frame: u32, local: &str) -> String {
    format!("f{frame}:{local}")
}

/// Public id of a frame. The top-level frame is always `f0`.
pub fn frame_id(frame: u32) -> String {
    format!("f{frame}")
}

/// Serialized origin of a frame URL. `about:blank`/`about:srcdoc` inherit the parent's
/// origin; data:, empty and unparsable URLs are opaque (`"null"`).
pub fn frame_origin(url: &str, parent_origin: Option<&str>) -> String {
    if url.starts_with("about:") {
        return parent_origin.unwrap_or("null").to_string();
    }
    url::Url::parse(url)
        .map(|parsed| parsed.origin().ascii_serialization())
        .unwrap_or_else(|_| "null".to_string())
}

/// Same-origin access is only possible between equal tuple origins; opaque origins are
/// never same-origin with anything.
pub fn is_cross_origin(origin: &str, parent_origin: &str) -> bool {
    origin == "null" || parent_origin == "null" || origin != parent_origin
}

/// One `<iframe>` element reported by the hosting frame's probe, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameHost {
    pub name: String,
    pub src: String,
}

/// Pair CEF child frames `(name, url)` with the hosting `<iframe>` elements. The frame
/// tree from CEF carries no element identity, so matching is a bounded heuristic: equal
/// non-empty name first, then equal URL, then the remaining hosts in document order.
pub fn match_frame_hosts(children: &[(String, String)], hosts: &[FrameHost]) -> Vec<Option<usize>> {
    let mut used = vec![false; hosts.len()];
    let mut matches = vec![None; children.len()];
    let mut claim = |pick: &dyn Fn(&(String, String), &FrameHost) -> bool,
                     matches: &mut Vec<Option<usize>>| {
        for (index, child) in children.iter().enumerate() {
            if matches[index].is_some() {
                continue;
            }
            if let Some(host) = (0..hosts.len()).find(|&h| !used[h] && pick(child, &hosts[h])) {
                used[host] = true;
                matches[index] = Some(host);
            }
        }
    };
    claim(
        &|child, host| !child.0.is_empty() && child.0 == host.name,
        &mut matches,
    );
    claim(
        &|child, host| !child.1.is_empty() && child.1 == host.src,
        &mut matches,
    );
    claim(&|_, _| true, &mut matches);
    matches
}

/// Rewrite one probe target/focus node produced inside frame `frame` into top-level terms:
/// qualified ref, `frameId`, and rect shifted by the frame's content-box offset.
pub fn qualify_probe_node(node: &mut Value, frame: u32, offset: (i32, i32)) {
    let Some(object) = node.as_object_mut() else {
        return;
    };
    if let Some(local) = object.get("ref").and_then(Value::as_str) {
        let qualified = frame_reference(frame, local);
        object.insert("ref".into(), Value::String(qualified));
    }
    object.insert("frameId".into(), Value::String(frame_id(frame)));
    if let Some(rect) = object.get_mut("rect").and_then(Value::as_object_mut) {
        for (key, delta) in [("x", offset.0), ("y", offset.1)] {
            if let Some(value) = rect.get(key).and_then(Value::as_i64) {
                rect.insert(key.into(), Value::from(value + delta as i64));
            }
        }
    }
}

/// Qualify the snapshot nodes of one cross-origin frame so they can be merged after the
/// top-level nodes: refs, frame chain, path, offset rects and origin flags.
pub fn qualify_frame_nodes(
    nodes: Vec<SnapshotNode>,
    frame: u32,
    host_chain: &str,
    offset: (i32, i32),
) -> Vec<SnapshotNode> {
    nodes
        .into_iter()
        .map(|mut node| {
            node.reference = frame_reference(frame, &node.reference);
            node.frame = Some(match node.frame.take() {
                Some(inner) => format!("{host_chain}>{inner}"),
                None => host_chain.to_string(),
            });
            node.path = format!("frame({host_chain})>{}", node.path);
            node.rect.x += offset.0;
            node.rect.y += offset.1;
            node.frame_id = Some(frame_id(frame));
            node.cross_origin = true;
            node
        })
        .collect()
}
