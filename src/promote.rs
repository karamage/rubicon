//! Promote a worker-loop Markdown spec to a permanent verify/gate spec by
//! stripping temporary worker-loop front matter keys (`worker`, `worker_command`,
//! `worker_prompt`, `worker_workdir`, `worker_timeout`, `max_iterations`,
//! `stuck_threshold`), preserving all other Markdown prose, tables, and
//! formatting verbatim.

use std::path::{Path, PathBuf};

const WORKER_KEYS: &[&str] = &[
    "worker",
    "worker_command",
    "worker_prompt",
    "worker_workdir",
    "worker_timeout",
    "max_iterations",
    "stuck_threshold",
];

#[derive(Clone, Debug)]
pub struct PromoteResult {
    pub promoted_text: String,
    pub removed_keys: Vec<String>,
}

/// Strip worker-loop front matter keys from `markdown` while keeping every
/// other line byte-identical.
pub fn strip_worker_frontmatter(markdown: &str) -> Result<PromoteResult, String> {
    let normalized = if markdown.contains('\r') {
        markdown.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        markdown.to_string()
    };
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return Err("spec has no front matter worker configuration (already in verify/gate mode)".to_string());
    };

    let mut out = String::from("---\n");
    let mut removed_keys = Vec::new();
    let mut skipping_list = false;
    let mut found_close = false;
    let mut body_offset = 4usize;

    for raw in rest.split_inclusive('\n') {
        body_offset += raw.len();
        let line = raw.trim_end_matches('\n');
        if line == "---" || line == "..." {
            out.push_str(raw);
            found_close = true;
            break;
        }
        let trimmed = line.trim_start();
        if skipping_list {
            if trimmed.starts_with("- ") || trimmed == "-" || (line.starts_with([' ', '\t']) && !trimmed.is_empty()) {
                continue;
            }
            skipping_list = false;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if !line.starts_with([' ', '\t']) && WORKER_KEYS.contains(&key) {
                removed_keys.push(key.to_string());
                if v.trim().is_empty() {
                    skipping_list = true;
                }
                continue;
            }
        }
        out.push_str(raw);
    }

    if !found_close {
        return Err("front matter is not closed with `---`".to_string());
    }
    if removed_keys.is_empty() {
        return Err("spec has no worker configuration to strip (already in verify/gate mode)".to_string());
    }

    out.push_str(&normalized[body_offset..]);
    Ok(PromoteResult {
        promoted_text: out,
        removed_keys,
    })
}

/// Move `original` into `<parent>/archive/<filename>`.
pub fn archive_original(original: &Path) -> Result<PathBuf, String> {
    let parent = original.parent().unwrap_or(Path::new("."));
    let fname = original
        .file_name()
        .ok_or_else(|| format!("cannot determine filename for `{}`", original.display()))?;
    let archive_dir = parent.join("archive");
    std::fs::create_dir_all(&archive_dir).map_err(|e| format!("cannot create archive directory `{}`: {e}", archive_dir.display()))?;
    let dest = archive_dir.join(fname);
    std::fs::rename(original, &dest).map_err(|e| format!("cannot archive `{}` to `{}`: {e}", original.display(), dest.display()))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_worker_keys_and_preserves_markdown() {
        let input = "---\nspec: checkout\ntier: standard\nworker: ./scripts/agent.sh\nworker_prompt: Implement fee logic\nmax_iterations: 5\nstuck_threshold: 2\ncoverage: 100\n---\n\n# Checkout\n\n- **FEE-001** Fees MUST be non-negative.\n";
        let res = strip_worker_frontmatter(input).unwrap();
        assert_eq!(res.removed_keys, vec!["worker", "worker_prompt", "max_iterations", "stuck_threshold"]);
        assert!(res.promoted_text.contains("spec: checkout"));
        assert!(res.promoted_text.contains("coverage: 100"));
        assert!(!res.promoted_text.contains("worker:"));
        assert!(!res.promoted_text.contains("max_iterations:"));
        assert!(res.promoted_text.ends_with("- **FEE-001** Fees MUST be non-negative.\n"));
    }

    #[test]
    fn rejects_spec_already_in_verify_mode() {
        let input = "---\nspec: checkout\ntier: standard\n---\n\n# Checkout\n";
        assert!(strip_worker_frontmatter(input).is_err());
    }
}
