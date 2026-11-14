//! Spec 007: how a ref is validated before acting. Without `revision` a ref is valid while
//! its element stays connected to the same live document (identity mode); with `revision`
//! the probe also requires that its document did not mutate since that snapshot (strict
//! mode). Pure host-side decision; the page probe applies it.

use super::*;

/// Page-side validation the probe applies when it resolves a ref.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefCheck {
    /// Valid while the element is connected to the document that issued the ref.
    Identity,
    /// Identity plus: the probe document's mutation counter must equal `expected`.
    Strict { expected: u64 },
}

impl RefCheck {
    /// Literal passed to the probe's `resolveRef(ref, expected)`.
    pub fn js_literal(&self) -> String {
        match self {
            Self::Identity => "null".to_string(),
            Self::Strict { expected } => expected.to_string(),
        }
    }
}

/// Decide the page-side check for `reference`. `revision` is the request's optional strict
/// revision (already validated host-side against the latest snapshot); `frame_revision` is
/// the mutation counter the frame's own probe reported in that snapshot, for `f<n>:r<m>`.
pub fn ref_check(
    reference: &str,
    revision: Option<u64>,
    frame_revision: Option<u64>,
) -> Result<RefCheck, CommandError> {
    let (frame, _) = parse_reference(reference)?;
    let Some(revision) = revision else {
        return Ok(RefCheck::Identity);
    };
    match frame {
        None => Ok(RefCheck::Strict { expected: revision }),
        Some(_) => frame_revision
            .map(|expected| RefCheck::Strict { expected })
            .ok_or_else(|| {
                CommandError::new(
                    "STALE_REFERENCE",
                    format!(
                        "Reference {reference} is stale: its frame has no revision in the latest crossOriginFrames snapshot"
                    ),
                )
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec007_r1_without_revision_refs_use_identity_mode() {
        assert_eq!(ref_check("r7", None, None).unwrap(), RefCheck::Identity);
        assert_eq!(
            ref_check("f2:r9", None, Some(4)).unwrap(),
            RefCheck::Identity
        );
        assert_eq!(RefCheck::Identity.js_literal(), "null");
    }

    #[test]
    fn spec007_r4_revision_selects_strict_mode() {
        assert_eq!(
            ref_check("r7", Some(5), None).unwrap(),
            RefCheck::Strict { expected: 5 }
        );
        // A cross-origin frame ref is checked against its own frame's snapshot revision.
        assert_eq!(
            ref_check("f2:r9", Some(5), Some(11)).unwrap(),
            RefCheck::Strict { expected: 11 }
        );
        assert_eq!(RefCheck::Strict { expected: 11 }.js_literal(), "11");
    }

    #[test]
    fn spec007_r4_strict_frame_ref_without_known_frame_revision_is_stale() {
        let error = ref_check("f2:r9", Some(5), None).unwrap_err();
        assert_eq!(error.code, "STALE_REFERENCE");
        assert!(error.message.contains("f2:r9"), "{}", error.message);
    }

    #[test]
    fn spec007_malformed_refs_are_invalid_arguments() {
        for invalid in ["", "r0", "x1", "f:r1", "f1r1", "f01:r1"] {
            assert_eq!(
                ref_check(invalid, None, None).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{invalid:?}"
            );
        }
    }
}
