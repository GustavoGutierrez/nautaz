//! Size and sha256 verification of a local artifact against a verified manifest.

use crate::manifest::ArtifactRef;
use crate::{Result, UpdateError, io_error};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// Streaming sha256 (lowercase hex) and byte count of a file.
pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut file = std::fs::File::open(path).map_err(|e| {
        io_error(
            "ARTIFACT_UNREADABLE",
            &format!("open {}", path.display()),
            e,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(|e| {
            io_error(
                "ARTIFACT_UNREADABLE",
                &format!("read {}", path.display()),
                e,
            )
        })?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hasher.update(&buffer[..read]);
    }
    Ok((hex(&hasher.finalize()), size))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The size is compared first (cheap, and a different size can never match the hash).
pub fn verify_artifact(path: &Path, expected: &ArtifactRef) -> Result<()> {
    let size = std::fs::metadata(path)
        .map_err(|e| {
            io_error(
                "ARTIFACT_UNREADABLE",
                &format!("stat {}", path.display()),
                e,
            )
        })?
        .len();
    if size != expected.size {
        return Err(UpdateError::new(
            "ARTIFACT_SIZE_MISMATCH",
            format!("artifact has {size} bytes, manifest says {}", expected.size),
        ));
    }
    let (sha256, hashed) = sha256_file(path)?;
    if hashed != expected.size || sha256 != expected.sha256 {
        return Err(UpdateError::new(
            "ARTIFACT_HASH_MISMATCH",
            format!(
                "artifact sha256 {sha256} does not match the manifest {}",
                expected.sha256
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn reference(path: &Path) -> ArtifactRef {
        let (sha256, size) = sha256_file(path).unwrap();
        ArtifactRef {
            url: "a.tar.gz".into(),
            sha256,
            size,
        }
    }

    #[test]
    fn f46_artifact_matches_size_and_hash() {
        let dir = TempDir::new("artifact");
        let path = dir.path().join("a.tar.gz");
        std::fs::write(&path, b"nautaz bundle").unwrap();
        let expected = reference(&path);
        assert_eq!(expected.size, 13);
        assert_eq!(expected.sha256.len(), 64);
        verify_artifact(&path, &expected).unwrap();
    }

    #[test]
    fn f46_tampered_artifact_is_rejected() {
        let dir = TempDir::new("artifact");
        let path = dir.path().join("a.tar.gz");
        std::fs::write(&path, b"nautaz bundle").unwrap();
        let expected = reference(&path);

        // Same size, one byte changed.
        std::fs::write(&path, b"nautaz bundlE").unwrap();
        assert_eq!(
            verify_artifact(&path, &expected).unwrap_err().code,
            "ARTIFACT_HASH_MISMATCH"
        );

        // Appended data.
        std::fs::write(&path, b"nautaz bundle!").unwrap();
        assert_eq!(
            verify_artifact(&path, &expected).unwrap_err().code,
            "ARTIFACT_SIZE_MISMATCH"
        );

        // Missing file.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            verify_artifact(&path, &expected).unwrap_err().code,
            "ARTIFACT_UNREADABLE"
        );
    }

    #[test]
    fn f46_known_sha256_vector() {
        let dir = TempDir::new("artifact");
        let path = dir.path().join("abc");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            (
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string(),
                3
            )
        );
    }
}
