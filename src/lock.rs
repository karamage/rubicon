//! Deterministic SHA-256 Contract Lock (`rubicon.lock`).
//!
//! Locks specs, generated gates, protected/locked test files (`protect:`,
//! `Lock:`, `Trace:`), Lean 4 theorem statements (`Proof:`), and a formal
//! contract fingerprint into a version-controlled JSON lockfile.
//!
//! During `rubicon loop`, the lockfile is loaded **once** into memory before
//! iteration 1, preventing TOCTOU races and preventing workers from bypassing
//! locks by editing `rubicon.lock` on disk.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analyze::Analysis;
use crate::ignore::{fnmatch, is_valid_lock_glob};
use crate::integrity::{hash_bytes, hash_file};
use crate::ir::Spec;

pub const LOCK_SCHEMA: &str = "rubicon.lock/v1";
pub const DEFAULT_LOCK_FILE: &str = "rubicon.lock";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedArtifact {
    pub path: String,
    pub kind: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecLock {
    pub spec_path: String,
    pub spec_name: String,
    pub contract_sha256: String,
    pub artifacts: Vec<LockedArtifact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockFile {
    pub schema: String,
    pub version: u32,
    pub specs: Vec<SpecLock>,
}

/// Pure-Rust recursive glob matcher supporting `**`, `*`, `?`, `[abc]`.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.trim_start_matches("./").split('/').filter(|s| !s.is_empty()).collect();
    let path_segs: Vec<&str> = path.trim_start_matches("./").split('/').filter(|s| !s.is_empty()).collect();
    glob_segs(&pat_segs, &path_segs)
}

fn glob_segs(pat: &[&str], path: &[&str]) -> bool {
    match (pat.first(), path.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            // `**` matches zero segments OR consumes one path segment.
            glob_segs(&pat[1..], path) || (!path.is_empty() && glob_segs(pat, &path[1..]))
        }
        (Some(p), Some(s)) => fnmatch(p, s) && glob_segs(&pat[1..], &path[1..]),
        _ => false,
    }
}

/// Expand a glob pattern relative to `root`, returning sorted relative paths
/// (with `/` separators). Pure Rust — works identically on Linux, macOS, Windows.
pub fn expand_glob(root: &Path, pattern: &str) -> Result<Vec<String>, String> {
    if !is_valid_lock_glob(pattern) {
        return Err(format!("invalid lock glob pattern `{pattern}` (contains unsafe characters)"));
    }
    let norm = pattern.trim_start_matches("./");
    // Fast path: literal file without glob wildcards.
    if !norm.contains(['*', '?', '[']) {
        let full = root.join(norm);
        if full.is_file() {
            return Ok(vec![norm.to_string()]);
        }
        return Ok(Vec::new());
    }
    let mut out = BTreeSet::new();
    walk_glob(root, root, norm, &mut out)?;
    Ok(out.into_iter().collect())
}

fn walk_glob(root: &Path, dir: &Path, pattern: &str, out: &mut BTreeSet<String>) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "target" | "node_modules" | ".lake") {
                continue;
            }
            walk_glob(root, &p, pattern, out)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if glob_matches(pattern, &rel_str) {
                    out.insert(rel_str);
                }
            }
        }
    }
    Ok(())
}

/// Derive the Lean module prefix from a fully qualified theorem name.
/// E.g., `Qed.Proofs.Termination.loop_terminates` -> `Some("Qed.Proofs.Termination")`.
pub fn target_to_module(target: &str) -> Option<String> {
    let parts: Vec<&str> = target.split('.').collect();
    if parts.len() < 2 {
        None
    } else {
        Some(parts[..parts.len() - 1].join("."))
    }
}

/// Convert a Lean module name to its source file path.
/// E.g., `Qed.Proofs.Termination` -> `Qed/Proofs/Termination.lean`.
pub fn module_to_path(module: &str) -> String {
    format!("{}.lean", module.replace('.', "/"))
}

/// Extract the short name from a fully qualified theorem name.
pub fn short_theorem_name(qualified: &str) -> &str {
    qualified.rsplit('.').next().unwrap_or(qualified)
}

/// Find top-level `:=` at bracket depth 0 (ignoring `:=` inside `()`, `{}`, `[]`
/// such as parameter defaults `(h : x := 0)`).
fn find_top_level_assignment(line: &str) -> Option<&str> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut depth: usize = 0;
    for i in 0..chars.len() {
        let (byte_idx, c) = chars[i];
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                if let Some(&(_, '=')) = chars.get(i + 1) {
                    return Some(&line[..byte_idx]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Extract a Lean 4 theorem statement (from `theorem <name>` up to top-level `:=`
/// or `where`), so workers can complete the proof body without breaking the lock,
/// while weakening the theorem statement IS detected!
pub fn extract_theorem_statement(source: &str, qualified_name: &str) -> Option<String> {
    let short = short_theorem_name(qualified_name);
    let lines: Vec<&str> = source.lines().collect();
    let prefixes = [
        format!("theorem {short}"),
        format!("private theorem {short}"),
        format!("protected theorem {short}"),
        format!("theorem {qualified_name}"),
        format!("private theorem {qualified_name}"),
        format!("protected theorem {qualified_name}"),
    ];
    let start_idx = lines.iter().position(|line| {
        let trimmed = line.trim_start();
        prefixes.iter().any(|pref| {
            trimmed
                .strip_prefix(pref.as_str())
                .is_some_and(|rest| rest.is_empty() || !rest.chars().next().unwrap().is_alphanumeric() && !matches!(rest.chars().next().unwrap(), '_' | '\''))
        })
    })?;

    let mut acc = String::new();
    for line in &lines[start_idx..] {
        let trimmed = line.trim_start();
        if trimmed == "where" || trimmed.starts_with("where ") {
            return Some(acc.trim_end().to_string());
        }
        if let Some(before) = find_top_level_assignment(line) {
            acc.push_str(before.trim_end());
            return Some(acc.trim_end().to_string());
        }
        acc.push_str(line);
        acc.push('\n');
    }
    None
}

/// Extract and SHA-256 hash a Lean 4 theorem statement relative to `root`.
pub fn hash_theorem_statement(root: &Path, target: &str) -> Result<LockedArtifact, String> {
    let module = target_to_module(target).ok_or_else(|| format!("invalid proof target `{target}`"))?;
    let rel = module_to_path(&module);
    let full = root.join(&rel);
    let source = std::fs::read_to_string(&full).map_err(|e| format!("proof source `{rel}` not found: {e}"))?;
    let statement = extract_theorem_statement(&source, target).ok_or_else(|| format!("theorem `{target}` not found in `{rel}`"))?;
    Ok(LockedArtifact {
        path: format!("theorem:{target}"),
        kind: "theorem".to_string(),
        sha256: hash_bytes(statement.as_bytes()),
    })
}

/// Compute a deterministic SHA-256 fingerprint of a spec's formal contract
/// (types, requirement IDs & strengths, decision table rows, state machine
/// transitions, and proof targets).
pub fn contract_fingerprint(spec: &Spec) -> String {
    let payload = serde_json::json!({
        "name": spec.meta.name,
        "tier": spec.meta.tier,
        "types": spec.types,
        "requirements": spec.requirements.iter().map(|r| serde_json::json!({
            "id": r.id,
            "strength": r.strength,
            "text": r.text,
            "proofs": r.proofs,
        })).collect::<Vec<_>>(),
        "decisions": spec.decisions,
        "machines": spec.machines,
    });
    let canonical = serde_json::to_string(&payload).unwrap_or_default();
    hash_bytes(canonical.as_bytes())
}

/// Generate a `SpecLock` entry for a single analyzed spec relative to `root`.
pub fn lock_spec(root: &Path, spec_path: &Path, analysis: &Analysis) -> Result<SpecLock, String> {
    let rel_spec = normalize_rel(root, spec_path);
    let mut artifacts = Vec::new();
    let mut seen_paths = BTreeSet::new();

    // 1. Lock the spec file itself.
    let spec_hash = hash_file(spec_path)?;
    seen_paths.insert(rel_spec.clone());
    artifacts.push(LockedArtifact {
        path: rel_spec.clone(),
        kind: "spec".to_string(),
        sha256: spec_hash,
    });

    // 2. Lock the committed `.meta` gate if it exists next to the spec.
    let gate_file = match &analysis.spec.meta.gate {
        Some(g) => spec_path.parent().unwrap_or(Path::new(".")).join(g),
        None => spec_path.with_extension("meta"),
    };
    if gate_file.is_file() {
        let rel_gate = normalize_rel(root, &gate_file);
        if seen_paths.insert(rel_gate.clone()) {
            artifacts.push(LockedArtifact {
                path: rel_gate,
                kind: "gate".to_string(),
                sha256: hash_file(&gate_file)?,
            });
        }
    }

    // 3. Collect all lock globs: front matter `protect:`, plus requirement `Lock:` globs.
    let mut globs: BTreeSet<String> = BTreeSet::new();
    for p in &analysis.spec.meta.protect {
        if is_valid_lock_glob(p) {
            globs.insert(p.clone());
        }
    }
    for r in &analysis.spec.requirements {
        for g in &r.locks {
            globs.insert(g.clone());
        }
    }
    for pattern in globs {
        let files = expand_glob(root, &pattern)?;
        for file in files {
            if seen_paths.insert(file.clone()) {
                let full = root.join(&file);
                artifacts.push(LockedArtifact {
                    path: file,
                    kind: "file".to_string(),
                    sha256: hash_file(&full)?,
                });
            }
        }
    }

    // 4. Auto-lock Lean 4 theorem statements from `Proof:` clauses.
    let mut proof_targets: BTreeSet<String> = BTreeSet::new();
    for r in &analysis.spec.requirements {
        for p in &r.proofs {
            if p.prover == "lean4" {
                proof_targets.insert(p.target.clone());
            }
        }
    }
    for target in proof_targets {
        let art = hash_theorem_statement(root, &target)?;
        if seen_paths.insert(art.path.clone()) {
            artifacts.push(art);
        }
    }

    // Deterministic order: sort artifacts by (kind priority, path).
    artifacts.sort_by(|a, b| (kind_order(&a.kind), &a.path).cmp(&(kind_order(&b.kind), &b.path)));

    Ok(SpecLock {
        spec_path: rel_spec,
        spec_name: analysis.spec.meta.name.clone(),
        contract_sha256: contract_fingerprint(&analysis.spec),
        artifacts,
    })
}

fn kind_order(k: &str) -> u8 {
    match k {
        "spec" => 0,
        "gate" => 1,
        "theorem" => 2,
        _ => 3,
    }
}

fn normalize_rel(root: &Path, path: &Path) -> String {
    let abs_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let abs_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    abs_path
        .strip_prefix(&abs_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

/// Build a complete deterministic `LockFile` across multiple specs.
pub fn generate_lock_file(root: &Path, entries: &[(PathBuf, Analysis)]) -> Result<LockFile, String> {
    let mut specs = Vec::new();
    for (p, a) in entries {
        specs.push(lock_spec(root, p, a)?);
    }
    specs.sort_by(|a, b| a.spec_path.cmp(&b.spec_path));
    Ok(LockFile {
        schema: LOCK_SCHEMA.to_string(),
        version: 1,
        specs,
    })
}

pub fn serialize_lock_file(lock: &LockFile) -> String {
    serde_json::to_string_pretty(lock).unwrap() + "\n"
}

pub fn parse_lock_file(input: &str) -> Result<LockFile, String> {
    let lock: LockFile = serde_json::from_str(input).map_err(|e| format!("failed to parse lock file: {e}"))?;
    if lock.version != 1 {
        return Err(format!("unsupported lock file version: {} (expected 1)", lock.version));
    }
    Ok(lock)
}

pub fn read_lock_file(path: &Path) -> Result<Option<LockFile>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    parse_lock_file(&text).map(Some)
}

pub fn write_lock_file(path: &Path, lock: &LockFile) -> Result<(), String> {
    std::fs::write(path, serialize_lock_file(lock)).map_err(|e| format!("cannot write `{}`: {e}", path.display()))
}

/// Verify a single locked artifact against disk. Returns `Some(violation)` on mismatch.
pub fn verify_artifact(root: &Path, artifact: &LockedArtifact) -> Option<String> {
    if let Some(target) = artifact.path.strip_prefix("theorem:") {
        match hash_theorem_statement(root, target) {
            Err(e) => Some(format!("cannot verify theorem lock `{target}`: {e}")),
            Ok(cur) if cur.sha256 != artifact.sha256 => Some(format!("theorem statement changed: `{target}`")),
            Ok(_) => None,
        }
    } else {
        let full = root.join(&artifact.path);
        if !full.exists() {
            return Some(format!("locked file deleted: `{}`", artifact.path));
        }
        match hash_file(&full) {
            Err(e) => Some(format!("cannot read locked file `{}`: {e}", artifact.path)),
            Ok(cur) if cur != artifact.sha256 => Some(format!(
                "locked file modified: `{}` (expected {}, got {})",
                artifact.path,
                &artifact.sha256[..12],
                &cur[..12]
            )),
            Ok(_) => None,
        }
    }
}

/// Verify all artifacts in a single `SpecLock`.
pub fn verify_spec_lock(root: &Path, spec_lock: &SpecLock) -> Vec<String> {
    let mut violations = Vec::new();
    for art in &spec_lock.artifacts {
        if let Some(v) = verify_artifact(root, art) {
            violations.push(format!("{}: {v}", spec_lock.spec_path));
        }
    }
    violations
}

/// Verify all specs in a `LockFile`.
pub fn verify_all_locks(root: &Path, lock: &LockFile) -> Vec<String> {
    let mut out = Vec::new();
    for s in &lock.specs {
        out.extend(verify_spec_lock(root, s));
    }
    out
}

/// Verify locks matching a specific spec path (normalized relative to `root`).
pub fn verify_locks_for_spec(root: &Path, lock: &LockFile, spec_path: &Path) -> Vec<String> {
    let rel = normalize_rel(root, spec_path);
    match lock.specs.iter().find(|s| s.spec_path == rel) {
        Some(sl) => verify_spec_lock(root, sl),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_double_star_and_wildcards() {
        assert!(glob_matches("tests/**/*.rs", "tests/cli.rs"));
        assert!(glob_matches("tests/**/*.rs", "tests/a/b/foo.rs"));
        assert!(!glob_matches("tests/**/*.rs", "src/main.rs"));
        assert!(glob_matches("src/*.rs", "src/lock.rs"));
        assert!(!glob_matches("src/*.rs", "src/extract/mod.rs"));
    }

    #[test]
    fn extracts_lean_theorem_with_default_param_assignment() {
        let src = r#"
namespace Proofs.Termination

theorem loop_terminates (cfg : LoopConfig) (h : cfg.maxIterations := 10) :
    forall s, terminates s := by
  exact trivial

end Proofs.Termination
"#;
        let stmt = extract_theorem_statement(src, "Proofs.Termination.loop_terminates").unwrap();
        assert!(stmt.contains("theorem loop_terminates"), "{stmt}");
        assert!(stmt.contains("(h : cfg.maxIterations := 10)"), "{stmt}");
        assert!(stmt.contains("terminates s"), "{stmt}");
        assert!(!stmt.contains("exact trivial"), "{stmt}");
    }

    #[test]
    fn theorem_body_change_keeps_lock_valid_but_statement_change_breaks_it() {
        let dir = std::env::temp_dir().join(format!("rubicon-thm-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Proofs")).unwrap();
        let lean_file = dir.join("Proofs/Term.lean");
        std::fs::write(&lean_file, "theorem foo (n : Nat) : n = n := by\n  sorry\n").unwrap();

        let locked = hash_theorem_statement(&dir, "Proofs.Term.foo").unwrap();

        // Filling in the proof body does NOT change the theorem statement hash.
        std::fs::write(&lean_file, "theorem foo (n : Nat) : n = n := by\n  rfl\n").unwrap();
        assert!(verify_artifact(&dir, &locked).is_none());

        // Weakening the theorem statement IS caught!
        std::fs::write(&lean_file, "theorem foo (n : Nat) : True := by\n  trivial\n").unwrap();
        let v = verify_artifact(&dir, &locked).unwrap();
        assert!(v.contains("theorem statement changed"), "{v}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
