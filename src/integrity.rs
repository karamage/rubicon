//! Content-addressed runtime spec integrity & git pinning (`--pin`).
//!
//! At load time, raw file bytes are hashed with SHA-256 and kept in memory as a
//! `PinnedSpec`. Verification checks that the file on disk has not changed
//! during execution (before worker spawn, before verification, after
//! verification), and when `--pin` is active, that the file is tracked by git
//! and has no uncommitted modifications relative to `HEAD`.

use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

/// A spec file pinned to its SHA-256 content digest at load time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedSpec {
    pub path: PathBuf,
    pub display_path: String,
    pub content_hash: String,
}

/// Compute lowercase hex SHA-256 digest of raw bytes.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Compute SHA-256 of a file's raw bytes on disk.
pub fn hash_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    Ok(hash_bytes(&bytes))
}

impl PinnedSpec {
    /// Read raw file bytes from `path` and pin their SHA-256 digest.
    pub fn pin(path: &Path) -> Result<Self, String> {
        let content_hash = hash_file(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            display_path: path.to_string_lossy().replace('\\', "/"),
            content_hash,
        })
    }
}

/// Verify that `pinned.path` on disk still matches the SHA-256 hash recorded at load time.
pub fn check_integrity(pinned: &PinnedSpec) -> Result<(), String> {
    let current = hash_file(&pinned.path).map_err(|e| format!("integrity check failed for `{}`: {e}", pinned.display_path))?;
    if current == pinned.content_hash {
        Ok(())
    } else {
        Err(format!(
            "spec file `{}` was modified during execution (expected sha256 {}, got {})",
            pinned.display_path,
            &pinned.content_hash[..12],
            &current[..12]
        ))
    }
}

/// Verify that `path` is tracked by git and matches its committed `HEAD` version.
pub fn check_git_clean(path: &Path) -> Result<(), String> {
    let abs = path.canonicalize().map_err(|e| format!("cannot resolve `{}`: {e}", path.display()))?;
    let parent = abs.parent().unwrap_or(Path::new("."));
    let top_out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(parent)
        .output()
        .map_err(|e| format!("git check failed for `{}`: {e}", path.display()))?;
    if !top_out.status.success() {
        return Err(format!("spec file `{}` is not inside a git repository (required by --pin)", path.display()));
    }
    let top = PathBuf::from(String::from_utf8_lossy(&top_out.stdout).trim());
    let top_canon = top.canonicalize().unwrap_or(top);
    let rel = abs
        .strip_prefix(&top_canon)
        .map_err(|_| format!("spec file `{}` is outside the git repository", path.display()))?;
    let rel_str = rel.to_string_lossy().replace('\\', "/");

    let tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "--", &rel_str])
        .current_dir(&top_canon)
        .output()
        .map_err(|e| format!("git ls-files failed for `{}`: {e}", path.display()))?;
    if !tracked.status.success() {
        return Err(format!("spec file `{}` is not tracked by git (--pin requires committed specs)", path.display()));
    }

    let diff = Command::new("git")
        .args(["diff", "HEAD", "--exit-code", "--", &rel_str])
        .current_dir(&top_canon)
        .output()
        .map_err(|e| format!("git diff failed for `{}`: {e}", path.display()))?;
    if !diff.status.success() {
        return Err(format!(
            "spec file `{}` has uncommitted changes (--pin requires specs to match HEAD)",
            path.display()
        ));
    }
    Ok(())
}

/// Run all integrity checks for a pinned spec: always checks content SHA-256,
/// and also checks git cleanliness when `require_git_pin` is true.
pub fn verify(pinned: &PinnedSpec, require_git_pin: bool) -> Result<(), String> {
    check_integrity(pinned)?;
    if require_git_pin {
        check_git_clean(&pinned.path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_detects_mid_run_modification() {
        let dir = std::env::temp_dir().join(format!("rubicon-integrity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("spec.md");
        std::fs::write(&file, "# Spec\n").unwrap();

        let pinned = PinnedSpec::pin(&file).unwrap();
        assert_eq!(pinned.content_hash.len(), 64);
        assert!(verify(&pinned, false).is_ok());

        std::fs::write(&file, "# Tampered\n").unwrap();
        let err = verify(&pinned, false).unwrap_err();
        assert!(err.contains("modified during execution"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
