use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;

use rubicon::analyze::{self, Analysis, Options};
use rubicon::compat::{self, CompatFormat};
use rubicon::diag::{Lang, Severity};
use rubicon::gherkin::TagExpr;
use rubicon::ignore;
use rubicon::integrity::{self, PinnedSpec};
use rubicon::lock::{self, DEFAULT_LOCK_FILE};
use rubicon::mutate;
use rubicon::promote;
use rubicon::report::{self, Format, Style};
use rubicon::source::SourceFile;
use rubicon::state_machine::{LoopConfig, DEFAULT_MAX_ITERATIONS, DEFAULT_STUCK_THRESHOLD};
use rubicon::verifier::{self, CriterionExecution, RunContext, VerificationResult};
use rubicon::worker_loop::{self, LoopFormat, LoopOptions, DEFAULT_WORKER_TIMEOUT_SECS};
use rubicon::{gate, rules, scenes};

const EXIT_OK: u8 = 0;
const EXIT_FAIL: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "rubicon",
    version,
    about = "Lint the logic of Markdown specs, lift them into structured data, prove models, lock contracts, and orchestrate deterministic Quality Gates & AI worker loops.",
    long_about = "rubicon reads a natural-language Markdown specification and:\n\
  1. checks its logical structure: ids, obligations (MUST/しなければならない), references,\n\
     contradictions, untestable wording, terminology;\n\
  2. lifts it into structured primary data (a deterministic JSON IR);\n\
  3. compiles decision tables and state machines into meta-lang and proves them\n\
     (complete, conflict-free, reachable, no dead ends) before any code runs;\n\
  4. locks specs, tests, and Lean 4 theorem statements into `rubicon.lock`;\n\
  5. runs deterministic Quality Gates (`gate`) and formally verified AI worker loops (`loop`).",
    after_help = "Exit codes: 0 = clean/passed, 1 = findings or verification failure, 2 = usage, I/O, spec, or integrity error.\nDocs: https://github.com/karamage/rubicon"
)]
struct Cli {
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, global = true)]
    color: ColorChoice,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, ValueEnum)]
enum Scene {
    /// The meta-lang Quality Gate
    Meta,
    /// The structured primary data (JSON)
    Ir,
    /// BDD features from Given/When/Then, MDG, and Gherkin blocks
    Gherkin,
    /// Compiled executable Cucumber Pickles (JSON)
    Pickles,
    /// Generative positive, boundary (BVA), and negative test vectors (JSON)
    Vectors,
    /// A requirement traceability matrix (Markdown)
    Trace,
}

#[derive(clap::Args)]
struct Common {
    /// Message language (default: front matter `lang`, else detected from the text)
    #[arg(long)]
    lang: Option<String>,
    /// Skip the meta-lang proof (structure and language rules only)
    #[arg(long)]
    no_formal: bool,
    /// Fail when formalization coverage is below this percentage
    #[arg(long, value_name = "PERCENT")]
    min_coverage: Option<u32>,
}

#[derive(clap::Args, Default)]
struct ScheduleFlags {
    /// Run only `always` criteria (skip `heavy` and `manual`; auto-enabled when CI=true)
    #[arg(long, conflicts_with_all = ["extended", "full"])]
    auto: bool,
    /// Run `always` and `heavy` criteria (skip `manual`; for thorough CI runs)
    #[arg(long, conflicts_with_all = ["auto", "full"])]
    extended: bool,
    /// Run all criteria including `manual` interactive checks (overrides CI=true)
    #[arg(long, conflicts_with_all = ["auto", "extended"])]
    full: bool,
}

impl ScheduleFlags {
    fn resolve(&self) -> RunContext {
        let explicit = if self.auto {
            Some(RunContext::Auto)
        } else if self.extended {
            Some(RunContext::Extended)
        } else if self.full {
            Some(RunContext::Full)
        } else {
            None
        };
        RunContext::resolve(explicit)
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Check the logical structure of Markdown specs and prove their tables and state machines
    Check {
        /// Markdown files or directories (default: spec.md, SPEC.md, specs/, docs/specs/)
        paths: Vec<PathBuf>,
        /// Output format: human, agent, json, jsonl, github or sarif
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
        /// Hide notes
        #[arg(short, long)]
        quiet: bool,
        /// Require spec files to be tracked by git and match HEAD (exit 2 on uncommitted edits)
        #[arg(long)]
        pin: bool,
        #[command(flatten)]
        common: Common,
    },
    /// Write the meta-lang Quality Gate generated from a spec (or verify it is up to date with --check)
    Build {
        path: PathBuf,
        /// Output file (default: front matter `gate`, else `<spec>.meta` next to the spec)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Do not write; fail if the existing gate differs from what the spec generates
        #[arg(long)]
        check: bool,
        #[command(flatten)]
        common: Common,
    },
    /// Print one rendering ("scene") of the spec: meta, ir, gherkin, pickles, vectors or trace
    Emit {
        path: PathBuf,
        #[arg(long, value_enum, default_value_t = Scene::Ir)]
        to: Scene,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Filter Gherkin / Pickles by a Cucumber tag expression (e.g. `@smoke and not @wip`)
        #[arg(long, value_name = "EXPR")]
        tags: Option<String>,
        /// Synthesize Gherkin Scenario Outlines + Examples from decision tables and state machines
        #[arg(long)]
        synthesize: bool,
        /// Omit negative / out-of-domain test vectors (for `--to vectors` or `--synthesize`)
        #[arg(long)]
        only_positive: bool,
        #[command(flatten)]
        common: Common,
    },
    /// Check backward compatibility between two spec versions (or against a git ref)
    Compat {
        /// Old spec path (when given two paths) or current spec path (with `--base <REF>`)
        first: PathBuf,
        /// New spec path (omit when using `--base <REF>`)
        second: Option<PathBuf>,
        /// Compare `first` against its version at this git ref (e.g. `main`, `HEAD~1`, `v0.1.0`)
        #[arg(long, value_name = "GIT_REF", conflicts_with = "second")]
        base: Option<String>,
        /// Output format: human, agent, json, github or markdown
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Fail on warnings too (e.g. weakened requirements or removed constraints)
        #[arg(long)]
        strict: bool,
        /// Message language (en or ja)
        #[arg(long)]
        lang: Option<String>,
    },
    /// Check the spec, build its gate, and run the gate + typed criteria against the codebase
    Gate {
        path: PathBuf,
        /// Output format for the gate run: human, agent, json, jsonl, github or sarif
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
        /// Skip command checks (static checks and proofs only)
        #[arg(long)]
        static_only: bool,
        /// Git ref that changes are measured against
        #[arg(long)]
        base: Option<String>,
        /// Downgrade ruler (protected file) failures to warnings — for humans editing the spec
        #[arg(long)]
        allow_ruler_changes: bool,
        /// Require the spec to be tracked by git and match HEAD (exit 2 on uncommitted edits)
        #[arg(long)]
        pin: bool,
        /// Verify locked artifacts in `rubicon.lock` before and after running the gate
        #[arg(long)]
        lock: bool,
        /// Path to the contract lock file (default: rubicon.lock)
        #[arg(long, default_value = DEFAULT_LOCK_FILE)]
        lock_file: PathBuf,
        #[command(flatten)]
        schedule: ScheduleFlags,
        #[command(flatten)]
        common: Common,
    },
    /// Break the spec's tables and state machines a little and report the changes no check notices
    Mutate {
        path: PathBuf,
        /// Mutate only the models of this requirement (repeatable)
        #[arg(long, value_name = "ID")]
        only: Vec<String>,
        /// Output format: human, agent or json
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Message language (en or ja)
        #[arg(long)]
        lang: Option<String>,
    },
    /// Run a formally verified worker loop: invoke an AI agent or script, verify gate + criteria, feed failures back, terminate deterministically
    Loop {
        path: PathBuf,
        /// Shell command to invoke the worker (overrides front matter `worker:`)
        #[arg(long)]
        worker: Option<String>,
        /// Base prompt for agent workers (overrides front matter `worker_prompt:`; passed via $RUBICON_WORKER_PROMPT)
        #[arg(long)]
        prompt: Option<String>,
        /// Working directory for the worker (overrides front matter `worker_workdir:`)
        #[arg(long)]
        workdir: Option<PathBuf>,
        /// Worker timeout in seconds (overrides front matter `worker_timeout:`, default 3600)
        #[arg(long)]
        timeout: Option<u64>,
        /// Maximum iterations before terminating (overrides front matter `max_iterations:`, default 10)
        #[arg(long)]
        max_iterations: Option<usize>,
        /// Consecutive identical failures before declaring stuck (overrides front matter `stuck_threshold:`, default 3)
        #[arg(long)]
        stuck_threshold: Option<usize>,
        /// Output format: human, agent, json, or jsonl
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Require the spec to match its git-committed HEAD version
        #[arg(long)]
        pin: bool,
        /// Skip contract lock verification even if `rubicon.lock` exists
        #[arg(long)]
        no_lock: bool,
        /// Path to the contract lock file (default: rubicon.lock)
        #[arg(long, default_value = DEFAULT_LOCK_FILE)]
        lock_file: PathBuf,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
        /// Skip command checks (static checks and proofs only)
        #[arg(long)]
        static_only: bool,
        /// Git ref that changes are measured against
        #[arg(long)]
        base: Option<String>,
        /// Downgrade ruler (protected file) failures to warnings
        #[arg(long)]
        allow_ruler_changes: bool,
        #[command(flatten)]
        schedule: ScheduleFlags,
        #[command(flatten)]
        common: Common,
    },
    /// Generate or verify `rubicon.lock` (SHA-256 contract lock of specs, gates, locked tests, and Lean 4 theorem statements)
    Lock {
        /// Spec files or directories (default: spec.md, SPEC.md, specs/, docs/specs/)
        paths: Vec<PathBuf>,
        /// Lock file path (default: rubicon.lock)
        #[arg(short, long, default_value = DEFAULT_LOCK_FILE)]
        output: PathBuf,
        /// Do not write; verify all locked artifacts on disk match the lock file
        #[arg(long)]
        check: bool,
        /// Output format: human, json, or jsonl
        #[arg(short, long, default_value = "human")]
        format: String,
        #[command(flatten)]
        common: Common,
    },
    /// Promote a worker-loop spec to a permanent verify/gate spec (strips worker front matter keys)
    Promote {
        path: PathBuf,
        /// Write promoted spec to this file (default: print to stdout unless --in-place is set)
        #[arg(short, long, conflicts_with = "in_place")]
        output: Option<PathBuf>,
        /// Rewrite the spec file in place
        #[arg(long, conflicts_with = "output")]
        in_place: bool,
        /// Move the original worker spec to `<parent>/archive/<filename>` after promoting (requires --output)
        #[arg(long, requires = "output")]
        archive: bool,
        /// Output format: human or json
        #[arg(short, long, default_value = "human")]
        format: String,
    },
    /// Explain a rule (or list all rules)
    Explain {
        code: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        /// Print the whole catalogue as Markdown (docs/rules.md)
        #[arg(long, conflicts_with = "code")]
        markdown: bool,
    },
    /// Write a starter spec that shows every construct rubicon understands
    Init {
        /// Where to write it
        #[arg(default_value = "spec.md")]
        path: PathBuf,
        /// ja or en
        #[arg(long, default_value = "ja")]
        lang: String,
        /// Overwrite an existing file
        #[arg(long)]
        force: bool,
    },
}

fn color_for(choice: ColorChoice, stream_is_tty: bool) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => stream_is_tty && std::env::var_os("NO_COLOR").is_none(),
    }
}

fn parse_lang(s: &Option<String>) -> Result<Option<Lang>, String> {
    match s {
        None => Ok(None),
        Some(v) => Lang::parse(v).map(Some).ok_or_else(|| format!("unknown language `{v}` (use `ja` or `en`)")),
    }
}

fn options(c: &Common) -> Result<Options, String> {
    Ok(Options {
        lang: parse_lang(&c.lang)?,
        no_formal: c.no_formal,
        min_coverage: c.min_coverage,
    })
}

fn collect_markdown(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let defaults = [
        PathBuf::from("spec.md"),
        PathBuf::from("SPEC.md"),
        PathBuf::from("specs"),
        PathBuf::from("docs/specs"),
    ];
    let roots: Vec<PathBuf> = if paths.is_empty() {
        defaults.iter().filter(|p| p.exists()).cloned().collect()
    } else {
        paths.to_vec()
    };
    if roots.is_empty() {
        return Err("no spec given and none found (looked for spec.md, SPEC.md, specs/, docs/specs/)\nhint: `rubicon check path/to/spec.md`, or `rubicon init` to start one".to_string());
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let ignore_patterns = ignore::read_ignore_patterns(&cwd);

    fn walk(root_base: &Path, dir: &Path, patterns: &[String], out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let rel = p.strip_prefix(root_base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if ignore::should_ignore_path(patterns, &name, &rel) {
                continue;
            }
            if p.is_dir() {
                let default_skip = name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "vendor" | "dist" | "build");
                if default_skip && !ignore::is_explicitly_unignored(patterns, &name, &rel) {
                    continue;
                }
                walk(root_base, &p, patterns, out)?;
            } else if name.ends_with(".md") || name.ends_with(".markdown") || name.ends_with(".feature") {
                out.push(p);
            }
        }
        Ok(())
    }
    for r in roots {
        if r.is_dir() {
            let local_pats = {
                let mut combined = ignore_patterns.clone();
                combined.extend(ignore::read_ignore_patterns(&r));
                combined
            };
            walk(&r, &r, &local_pats, &mut out).map_err(|e| format!("cannot read `{}`: {e}", r.display()))?;
        } else if r.exists() {
            out.push(r);
        } else {
            return Err(format!("`{}` does not exist", r.display()));
        }
    }
    Ok(out)
}

fn gate_path(a: &Analysis, path: &Path, output: Option<&Path>) -> PathBuf {
    if let Some(o) = output {
        return o.to_path_buf();
    }
    if let Some(g) = &a.spec.meta.gate {
        return path.parent().unwrap_or(Path::new(".")).join(g);
    }
    path.with_extension("meta")
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let out_tty = std::io::stdout().is_terminal();
    let err_tty = std::io::stderr().is_terminal();
    let code = match run(cli, out_tty, err_tty) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rubicon: error: {e}");
            EXIT_USAGE
        }
    };
    ExitCode::from(code)
}

fn write_or_print(output: Option<&Path>, text: &str) -> Result<(), String> {
    match output {
        Some(p) => std::fs::write(p, text).map_err(|e| format!("cannot write `{}`: {e}", p.display())),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn run(cli: Cli, out_tty: bool, err_tty: bool) -> Result<u8, String> {
    match cli.cmd {
        Cmd::Check {
            paths,
            format,
            strict,
            quiet,
            pin,
            common,
        } => {
            let fmt = Format::parse(&format).ok_or_else(|| format!("unknown format `{format}` (human, agent, json, jsonl, github, sarif)"))?;
            let opts = options(&common)?;
            let files = collect_markdown(&paths)?;
            let mut all = Vec::new();
            for f in &files {
                let pinned = PinnedSpec::pin(f)?;
                if pin {
                    integrity::verify(&pinned, true).map_err(|e| format!("integrity violation: {e}"))?;
                }
                all.push(analyze::analyze_file(f, &opts)?);
                if pin {
                    integrity::verify(&pinned, true).map_err(|e| format!("integrity violation: {e}"))?;
                }
            }
            let style = Style {
                color: color_for(cli.color, out_tty),
            };
            let text = match fmt {
                Format::Human => report::render_human(&all, &style, opts.min_coverage, quiet),
                Format::Agent => report::render_agent(&all, opts.min_coverage),
                Format::Json => serde_json::to_string_pretty(&report::report_json(&all)).unwrap() + "\n",
                Format::Jsonl => report::report_jsonl(&all),
                Format::Github => {
                    let mut t = report::render_github(&all);
                    t.push_str(&report::render_human(&all, &Style { color: false }, opts.min_coverage, true));
                    t
                }
                Format::Sarif => serde_json::to_string_pretty(&report::report_sarif(&all)).unwrap() + "\n",
            };
            print!("{text}");
            let errors: usize = all.iter().map(|a| a.errors()).sum();
            let warnings: usize = all.iter().map(|a| a.warnings()).sum();
            Ok(if errors > 0 || (strict && warnings > 0) { EXIT_FAIL } else { EXIT_OK })
        }
        Cmd::Mutate { path, only, format, lang } => {
            if !matches!(format.as_str(), "human" | "agent" | "json") {
                return Err(format!("unknown format `{format}` (human, agent, json)"));
            }
            let opts = Options {
                lang: parse_lang(&lang)?,
                ..Options::default()
            };
            let a = analyze::analyze_file(&path, &opts)?;
            if a.errors() > 0 {
                return Err(format!(
                    "the spec has {} error(s); fix them first (`rubicon check {}`)",
                    a.errors(),
                    path.display()
                ));
            }
            // Commands run where the gate runs them: next to the generated gate.
            let target = gate_path(&a, &path, None);
            let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            let root = dir.canonicalize().map_err(|e| format!("cannot resolve `{}`: {e}", dir.display()))?;
            let rep = mutate::run(&a.spec, &a.base_dir, &root, &only, a.lang)?;
            match format.as_str() {
                "json" => println!("{}", serde_json::to_string_pretty(&mutate::render_json(&rep)).unwrap()),
                f => print!("{}", mutate::render_text(&rep, f == "human" && color_for(cli.color, out_tty), a.lang)),
            }
            Ok(if rep.passed() { EXIT_OK } else { EXIT_FAIL })
        }
        Cmd::Build { path, output, check, common } => {
            let opts = options(&common)?;
            let a = analyze::analyze_file(&path, &opts)?;
            let style = Style {
                color: color_for(cli.color, err_tty),
            };
            let formal_errors: Vec<_> = a
                .diags
                .iter()
                .filter(|d| d.severity == Severity::Error && (d.code.starts_with("RB09") || d.code.starts_with("RB05") || d.code.starts_with("RB06")))
                .collect();
            if !formal_errors.is_empty() {
                for d in &formal_errors {
                    eprint!("{}", report::render_diag(&a, d, &style));
                }
                return Err(format!(
                    "the spec does not compile to a valid gate ({} error(s) above); run `rubicon check {}`",
                    formal_errors.len(),
                    path.display()
                ));
            }
            let target = gate_path(&a, &path, output.as_deref());
            if check {
                let existing = std::fs::read_to_string(&target).unwrap_or_default();
                if existing != a.generated.text {
                    eprintln!(
                        "error[RB1002]: {} `{}` {}\n  = help: run `rubicon build {}` and commit the result",
                        a.lang.t("generated gate", "生成ゲート"),
                        target.display(),
                        a.lang.t("is out of date with the spec", "が仕様と一致していません"),
                        path.display()
                    );
                    return Ok(EXIT_FAIL);
                }
                eprintln!("{} {}", target.display(), a.lang.t("is up to date", "は最新です"));
                return Ok(EXIT_OK);
            }
            std::fs::write(&target, &a.generated.text).map_err(|e| format!("cannot write `{}`: {e}", target.display()))?;
            let m = &a.spec.metrics;
            let n = |k: usize, one: &'static str, many: &'static str, ja: &'static str| format!("{k} {}", a.lang.t(if k == 1 { one } else { many }, ja));
            eprintln!(
                "{} {} ({}, {}, {}; {} {}%)",
                a.lang.t("wrote", "書き出しました:"),
                target.display(),
                n(m.requirements, "requirement", "requirements", "要件"),
                n(m.decisions, "decision table", "decision tables", "判定表"),
                n(m.machines, "state machine", "state machines", "状態遷移"),
                a.lang.t("formalization", "形式化"),
                m.coverage
            );
            Ok(EXIT_OK)
        }
        Cmd::Emit {
            path,
            to,
            output,
            tags,
            synthesize,
            only_positive,
            common,
        } => {
            let opts = options(&common)?;
            let tag_expr = match &tags {
                Some(t) => Some(TagExpr::parse(t)?),
                None => None,
            };
            let a = analyze::analyze_file(&path, &opts)?;
            let text = match to {
                Scene::Meta => a.generated.text.clone(),
                Scene::Ir => serde_json::to_string_pretty(&a.spec).unwrap() + "\n",
                Scene::Gherkin => scenes::gherkin_with_options(
                    &a.spec,
                    &scenes::GherkinOptions {
                        tags: tag_expr.as_ref(),
                        synthesize,
                        include_negative: !only_positive,
                    },
                ),
                Scene::Pickles => scenes::pickles_json(&a.spec, tag_expr.as_ref()),
                Scene::Vectors => scenes::vectors_json(&a.spec, !only_positive),
                Scene::Trace => scenes::trace_matrix(&a.spec),
            };
            write_or_print(output.as_deref(), &text)?;
            Ok(EXIT_OK)
        }
        Cmd::Compat {
            first,
            second,
            base,
            format,
            strict,
            lang,
        } => {
            let fmt = CompatFormat::parse(&format).ok_or_else(|| format!("unknown format `{format}` (human, agent, json, github, markdown)"))?;
            let forced_lang = parse_lang(&lang)?;
            let opts = Options {
                lang: forced_lang,
                no_formal: true,
                min_coverage: None,
            };
            let (old_a, new_a) = match (second, base) {
                (Some(new_path), None) => (analyze::analyze_file(&first, &opts)?, analyze::analyze_file(&new_path, &opts)?),
                (None, Some(git_ref)) => {
                    let new_a = analyze::analyze_file(&first, &opts)?;
                    let old_text = read_from_git(&git_ref, &first)?;
                    let old_label = format!("{git_ref}:{}", first.to_string_lossy().replace('\\', "/"));
                    let old_a = analyze::analyze_source(SourceFile::new(old_label, old_text), &new_a.base_dir, &opts);
                    (old_a, new_a)
                }
                _ => {
                    return Err(
                        "provide two spec files (`rubicon compat old.md new.md`) or `--base <git-ref>` (`rubicon compat spec.md --base main`)".to_string(),
                    );
                }
            };
            let msg_lang = forced_lang.unwrap_or(new_a.lang);
            let rep = compat::compare(&old_a.spec, &new_a.spec, msg_lang);
            let text = match fmt {
                CompatFormat::Human => compat::render_human(&rep, color_for(cli.color, out_tty), msg_lang),
                CompatFormat::Agent => compat::render_agent(&rep, msg_lang),
                CompatFormat::Json => serde_json::to_string_pretty(&compat::render_json(&rep)).unwrap() + "\n",
                CompatFormat::Github => {
                    let mut t = compat::render_github(&rep);
                    t.push_str(&compat::render_human(&rep, false, msg_lang));
                    t
                }
                CompatFormat::Markdown => compat::render_markdown(&rep, msg_lang),
            };
            print!("{text}");
            Ok(if !rep.compatible || (strict && rep.warnings > 0) {
                EXIT_FAIL
            } else {
                EXIT_OK
            })
        }
        Cmd::Gate {
            path,
            format,
            strict,
            static_only,
            base,
            allow_ruler_changes,
            pin,
            lock: check_lock,
            lock_file,
            schedule,
            common,
        } => {
            let is_jsonl = matches!(format.as_str(), "jsonl" | "json-lines" | "ndjson");
            let meta_fmt = if is_jsonl {
                meta_lang::report::Format::Agent
            } else {
                meta_lang::report::Format::parse(&format).ok_or_else(|| format!("unknown format `{format}` (human, agent, json, jsonl, github, sarif)"))?
            };
            let pinned = PinnedSpec::pin(&path)?;
            integrity::verify(&pinned, pin).map_err(|e| format!("integrity violation: {e}"))?;

            let project_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let active_lock = if check_lock {
                let lf =
                    lock::read_lock_file(&lock_file)?.ok_or_else(|| format!("lock file `{}` not found (run `rubicon lock` first)", lock_file.display()))?;
                let violations = lock::verify_locks_for_spec(&project_root, &lf, &path);
                if !violations.is_empty() {
                    return Err(format!("contract lock violation: {}", violations.join("; ")));
                }
                Some(lf)
            } else {
                None
            };

            let opts = options(&common)?;
            let a = analyze::analyze_file(&path, &opts)?;
            let style = Style {
                color: color_for(cli.color, err_tty),
            };
            let errors: Vec<_> = a.diags.iter().filter(|d| d.severity == Severity::Error).collect();
            for d in &errors {
                eprint!("{}", report::render_diag(&a, d, &style));
            }
            if a.diags.iter().any(|d| d.severity == Severity::Error && d.code.starts_with("RB09")) {
                return Err("the spec does not compile to a valid gate".to_string());
            }
            let target = gate_path(&a, &path, None);
            let existing = std::fs::read_to_string(&target).unwrap_or_default();
            if existing != a.generated.text {
                std::fs::write(&target, &a.generated.text).map_err(|e| format!("cannot write `{}`: {e}", target.display()))?;
                eprintln!("{} {}", a.lang.t("updated", "更新しました:"), target.display());
            }

            let run_ctx = schedule.resolve();
            let all_typed = verifier::collect_criteria(&a.spec);
            let typed = verifier::filter_by_schedule(&all_typed, run_ctx);

            if is_jsonl {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "type": "spec_start",
                        "spec": a.spec.meta.name,
                        "criteria_count": 1 + typed.len(),
                    }))
                    .unwrap()
                );
            }

            let (text, code) = gate::run(
                &target,
                &gate::GateOptions {
                    format: meta_fmt,
                    color: color_for(cli.color, out_tty),
                    strict,
                    static_only,
                    base,
                    allow_ruler_changes,
                },
            );

            let mut typed_execs: Vec<CriterionExecution> = Vec::new();
            if is_jsonl {
                let gate_exec = CriterionExecution::from_result(
                    "GATE",
                    "gate",
                    &format!("Quality Gate ({})", target.display()),
                    rubicon::ir::Schedule::Always,
                    if code == 0 {
                        VerificationResult::Passed {
                            details: "meta-lang quality gate passed".into(),
                        }
                    } else {
                        VerificationResult::Failed {
                            details: verifier::truncate_tail(text.trim(), verifier::MAX_OUTPUT_LEN),
                        }
                    },
                    Some(code as i32),
                    None,
                );
                println!("{}", serde_json::to_string(&gate_exec).unwrap());
            } else {
                print!("{text}");
            }

            // Execute schedule-filtered typed criteria (Property, Proof, Review, Human, Skip).
            let workdir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            let color_out = color_for(cli.color, out_tty);
            if !typed.is_empty() && !is_jsonl && format != "json" && format != "sarif" {
                println!();
            }
            for crit in &typed {
                let ex = verifier::verify_criterion(crit, workdir);
                if is_jsonl {
                    println!("{}", serde_json::to_string(&ex).unwrap());
                } else if format != "json" && format != "sarif" {
                    let tag = match &ex.outcome {
                        VerificationResult::Passed { .. } => {
                            if color_out {
                                "\x1b[32mPASS\x1b[0m"
                            } else {
                                "PASS"
                            }
                        }
                        VerificationResult::Failed { .. } => {
                            if color_out {
                                "\x1b[31mFAIL\x1b[0m"
                            } else {
                                "FAIL"
                            }
                        }
                        VerificationResult::Skipped { .. } => {
                            if color_out {
                                "\x1b[33mSKIP\x1b[0m"
                            } else {
                                "SKIP"
                            }
                        }
                    };
                    if let VerificationResult::Skipped { reason } = &ex.outcome {
                        println!("  [{tag}] {} — {reason}", ex.description);
                    } else {
                        println!("  [{tag}] {}", ex.description);
                        if ex.outcome.is_failed() && !ex.details.is_empty() {
                            for line in ex.details.lines().take(8) {
                                println!("         {line}");
                            }
                        }
                    }
                }
                typed_execs.push(ex);
            }

            // Post-verification integrity & lock check (catches verifier tampering).
            integrity::verify(&pinned, pin).map_err(|e| format!("integrity violation: {e}"))?;
            if let Some(lf) = &active_lock {
                let violations = lock::verify_locks_for_spec(&project_root, lf, &path);
                if !violations.is_empty() {
                    return Err(format!("contract lock violation: {}", violations.join("; ")));
                }
            }

            let typed_failed = !verifier::all_passed(&typed_execs);
            let spec_fail = !errors.is_empty() || (strict && a.warnings() > 0);
            let final_code = code.max(if spec_fail || typed_failed { EXIT_FAIL } else { EXIT_OK });
            if is_jsonl {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "type": "spec_done",
                        "spec": a.spec.meta.name,
                        "passed": final_code == 0,
                    }))
                    .unwrap()
                );
            }
            Ok(final_code)
        }
        Cmd::Loop {
            path,
            worker,
            prompt,
            workdir,
            timeout,
            max_iterations,
            stuck_threshold,
            format,
            pin,
            no_lock,
            lock_file,
            strict,
            static_only,
            base,
            allow_ruler_changes,
            schedule,
            common,
        } => {
            let fmt = LoopFormat::parse(&format).ok_or_else(|| format!("unknown format `{format}` (human, agent, json, jsonl)"))?;
            let analyze_opts = options(&common)?;
            let preview = analyze::analyze_file(&path, &analyze_opts)?;
            let fm_worker = preview.spec.meta.worker.as_ref();

            let worker_command = worker
                .or_else(|| fm_worker.and_then(|w| w.command.clone()))
                .ok_or_else(|| "no worker command configured — pass `--worker <cmd>` or set `worker:` in front matter".to_string())?;
            let worker_prompt = prompt.or_else(|| fm_worker.and_then(|w| w.prompt.clone()));
            let workdir = workdir
                .or_else(|| fm_worker.and_then(|w| w.workdir.as_ref()).map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("."));
            let worker_timeout_secs = timeout
                .or_else(|| fm_worker.and_then(|w| w.timeout_secs))
                .unwrap_or(DEFAULT_WORKER_TIMEOUT_SECS);
            let max_iter = max_iterations
                .or_else(|| fm_worker.and_then(|w| w.max_iterations))
                .unwrap_or(DEFAULT_MAX_ITERATIONS);
            let stuck = stuck_threshold
                .or_else(|| fm_worker.and_then(|w| w.stuck_threshold))
                .unwrap_or(DEFAULT_STUCK_THRESHOLD);
            if max_iter == 0 || stuck == 0 {
                return Err("`max_iterations` and `stuck_threshold` must be at least 1".to_string());
            }

            let opts = LoopOptions {
                worker_command,
                worker_prompt,
                workdir,
                worker_timeout_secs,
                config: LoopConfig {
                    max_iterations: max_iter,
                    stuck_threshold: stuck,
                },
                format: fmt,
                color: color_for(cli.color, out_tty),
                context: schedule.resolve(),
                pin,
                no_lock,
                lock_path: lock_file,
                strict,
                static_only,
                base,
                allow_ruler_changes,
                analyze_opts,
            };
            worker_loop::run(&path, &opts)
        }
        Cmd::Lock {
            paths,
            output,
            check,
            format,
            common,
        } => {
            let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if check {
                let lf =
                    lock::read_lock_file(&output)?.ok_or_else(|| format!("lock file `{}` not found (run `rubicon lock` to generate)", output.display()))?;
                let violations = lock::verify_all_locks(&root, &lf);
                let ok = violations.is_empty();
                match format.as_str() {
                    "json" => println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "schema": "rubicon.lock_check/v1",
                            "lock_file": output.display().to_string(),
                            "passed": ok,
                            "violations": violations,
                        }))
                        .unwrap()
                    ),
                    "jsonl" | "json-lines" | "ndjson" => {
                        for v in &violations {
                            println!("{}", serde_json::to_string(&json!({ "type": "contract_violation", "message": v })).unwrap());
                        }
                        println!(
                            "{}",
                            serde_json::to_string(&json!({ "type": "lock_check_done", "passed": ok, "violations": violations.len() })).unwrap()
                        );
                    }
                    "human" | "text" => {
                        if ok {
                            println!("✓ {} verified ({} spec(s) clean)", output.display(), lf.specs.len());
                        } else {
                            eprintln!("✗ {} has {} violation(s):", output.display(), violations.len());
                            for v in &violations {
                                eprintln!("  - {v}");
                            }
                        }
                    }
                    _ => return Err(format!("unknown format `{format}` (human, json, jsonl)")),
                }
                return Ok(if ok { EXIT_OK } else { EXIT_FAIL });
            }

            let opts = options(&common)?;
            let files = collect_markdown(&paths)?;
            let mut entries = Vec::new();
            for f in files {
                let a = analyze::analyze_file(&f, &opts)?;
                entries.push((f, a));
            }
            let lf = lock::generate_lock_file(&root, &entries)?;
            lock::write_lock_file(&output, &lf)?;
            let artifact_count: usize = lf.specs.iter().map(|s| s.artifacts.len()).sum();
            match format.as_str() {
                "json" => print!("{}", lock::serialize_lock_file(&lf)),
                "jsonl" | "json-lines" | "ndjson" => println!("{}", serde_json::to_string(&lf).unwrap()),
                "human" | "text" => {
                    println!("Locked {} artifact(s) across {} spec(s) → {}", artifact_count, lf.specs.len(), output.display());
                }
                _ => return Err(format!("unknown format `{format}` (human, json, jsonl)")),
            }
            Ok(EXIT_OK)
        }
        Cmd::Promote {
            path,
            output,
            in_place,
            archive,
            format,
        } => {
            let raw = std::fs::read_to_string(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
            let res = promote::strip_worker_frontmatter(&raw)?;
            let dest = if in_place { Some(path.clone()) } else { output };
            if let Some(p) = &dest {
                std::fs::write(p, &res.promoted_text).map_err(|e| format!("cannot write `{}`: {e}", p.display()))?;
            }
            let archived_to = if archive { Some(promote::archive_original(&path)?) } else { None };
            match format.as_str() {
                "json" => println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": "rubicon.promote/v1",
                        "source": path.display().to_string(),
                        "output": dest.as_ref().map(|p| p.display().to_string()),
                        "archived_to": archived_to.as_ref().map(|p| p.display().to_string()),
                        "removed_keys": res.removed_keys,
                    }))
                    .unwrap()
                ),
                "human" | "text" => match dest {
                    Some(p) => {
                        eprintln!("Promoted `{}` → `{}` (stripped: {})", path.display(), p.display(), res.removed_keys.join(", "));
                        if let Some(arch) = archived_to {
                            eprintln!("Archived original → `{}`", arch.display());
                        }
                    }
                    None => print!("{}", res.promoted_text),
                },
                _ => return Err(format!("unknown format `{format}` (human, json)")),
            }
            Ok(EXIT_OK)
        }
        Cmd::Explain { markdown: true, .. } => {
            print!("{}", rules::catalogue_markdown());
            Ok(EXIT_OK)
        }
        Cmd::Explain { code, lang, .. } => {
            let l = parse_lang(&lang)?.unwrap_or_else(|| {
                let env = std::env::var("LANG").unwrap_or_default();
                if env.starts_with("ja") {
                    Lang::Ja
                } else {
                    Lang::En
                }
            });
            match code {
                Some(c) => {
                    let r = rules::find(&c).ok_or_else(|| format!("no rule `{c}` (see `rubicon explain`)"))?;
                    println!("{} {} [{}]\n", r.code, r.title(l), r.severity.label());
                    println!("{}\n", r.why(l));
                    if !r.bad.is_empty() {
                        println!("{}\n{}\n", l.t("Flagged:", "検出される例:"), indent(r.bad));
                    }
                    if !r.good.is_empty() {
                        println!("{}\n{}", l.t("Instead:", "直し方:"), indent(r.good));
                    }
                }
                None => {
                    for r in rules::RULES {
                        println!("{}  {:<7}  {}", r.code, r.severity.label(), r.title(l));
                    }
                }
            }
            Ok(EXIT_OK)
        }
        Cmd::Init { path, lang, force } => {
            if path.exists() && !force {
                return Err(format!("`{}` already exists (use --force to overwrite)", path.display()));
            }
            let text = match Lang::parse(&lang) {
                Some(Lang::En) => include_str!("../examples/checkout-en/spec.md"),
                Some(Lang::Ja) => include_str!("../examples/checkout/spec.md"),
                None => return Err(format!("unknown language `{lang}` (use `ja` or `en`)")),
            };
            std::fs::write(&path, text).map_err(|e| format!("cannot write `{}`: {e}", path.display()))?;
            eprintln!("wrote {} — next: `rubicon check {}`", path.display(), path.display());
            Ok(EXIT_OK)
        }
    }
}

fn read_from_git(git_ref: &str, path: &Path) -> Result<String, String> {
    let abs = path.canonicalize().map_err(|e| format!("cannot resolve `{}`: {e}", path.display()))?;
    let parent = abs.parent().unwrap_or(Path::new("."));
    let top_out = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(parent)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !top_out.status.success() {
        return Err(format!(
            "cannot locate git repository for `{}`: {}",
            path.display(),
            String::from_utf8_lossy(&top_out.stderr).trim()
        ));
    }
    let top = PathBuf::from(String::from_utf8_lossy(&top_out.stdout).trim());
    let top_canon = top.canonicalize().unwrap_or(top);
    let rel = abs
        .strip_prefix(&top_canon)
        .map_err(|_| format!("`{}` is outside the git repository", path.display()))?;
    let spec_ref = format!("{git_ref}:{}", rel.to_string_lossy().replace('\\', "/"));
    let out = std::process::Command::new("git")
        .args(["show", &spec_ref])
        .current_dir(&top_canon)
        .output()
        .map_err(|e| format!("failed to run git show: {e}"))?;
    if !out.status.success() {
        return Err(format!("cannot read `{spec_ref}` from git: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("`{spec_ref}` is not valid UTF-8: {e}"))
}

fn indent(s: &str) -> String {
    s.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}
