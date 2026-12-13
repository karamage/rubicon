use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use rubicon::analyze::{self, Analysis, Options};
use rubicon::compat::{self, CompatFormat};
use rubicon::diag::{Lang, Severity};
use rubicon::gherkin::TagExpr;
use rubicon::report::{self, Format, Style};
use rubicon::source::SourceFile;
use rubicon::{gate, rules, scenes};

const EXIT_OK: u8 = 0;
const EXIT_FAIL: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "rubicon",
    version,
    about = "Lint the logic of Markdown specs, lift them into structured data, and compile them into a proved meta-lang Quality Gate.",
    long_about = "rubicon reads a natural-language Markdown specification and\n\
  1. checks its logical structure: ids, obligations (MUST/しなければならない), references,\n     contradictions, untestable wording, terminology;\n\
  2. lifts it into structured primary data (a deterministic JSON IR);\n\
  3. compiles decision tables and state machines into meta-lang and proves them\n     (complete, conflict-free, reachable, no dead ends) before any code runs;\n\
  4. emits a Quality Gate (`.meta`) that CI and coding agents cannot argue with.",
    after_help = "Exit codes: 0 = clean, 1 = findings (errors, or warnings with --strict), 2 = usage or I/O error.\nDocs: https://github.com/karamage/rubicon"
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

#[derive(Subcommand)]
enum Cmd {
    /// Check the logical structure of Markdown specs and prove their tables and state machines
    Check {
        /// Markdown files or directories (default: spec.md, SPEC.md, specs/, docs/specs/)
        paths: Vec<PathBuf>,
        /// Output format: human, agent, json, github or sarif
        #[arg(short, long, default_value = "human")]
        format: String,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
        /// Hide notes
        #[arg(short, long)]
        quiet: bool,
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
    /// Check the spec, build its gate, and run the gate against the codebase (meta check)
    Gate {
        path: PathBuf,
        /// Output format for the gate run: human, agent, json, github or sarif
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
        #[command(flatten)]
        common: Common,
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
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "vendor" | "dist" | "build") {
                    continue;
                }
                walk(&p, out)?;
            } else if name.ends_with(".md") || name.ends_with(".markdown") || name.ends_with(".feature") {
                out.push(p);
            }
        }
        Ok(())
    }
    for r in roots {
        if r.is_dir() {
            walk(&r, &mut out).map_err(|e| format!("cannot read `{}`: {e}", r.display()))?;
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
            common,
        } => {
            let fmt = Format::parse(&format).ok_or_else(|| format!("unknown format `{format}` (human, agent, json, github, sarif)"))?;
            let opts = options(&common)?;
            let files = collect_markdown(&paths)?;
            let mut all = Vec::new();
            for f in &files {
                all.push(analyze::analyze_file(f, &opts)?);
            }
            let style = Style {
                color: color_for(cli.color, out_tty),
            };
            let text = match fmt {
                Format::Human => report::render_human(&all, &style, opts.min_coverage, quiet),
                Format::Agent => report::render_agent(&all, opts.min_coverage),
                Format::Json => serde_json::to_string_pretty(&report::report_json(&all)).unwrap() + "\n",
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
            common,
        } => {
            let fmt = meta_lang::report::Format::parse(&format).ok_or_else(|| format!("unknown format `{format}`"))?;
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
            let (text, code) = gate::run(
                &target,
                &gate::GateOptions {
                    format: fmt,
                    color: color_for(cli.color, out_tty),
                    strict,
                    static_only,
                    base,
                    allow_ruler_changes,
                },
            );
            print!("{text}");
            let spec_fail = !errors.is_empty() || (strict && a.warnings() > 0);
            Ok(code.max(if spec_fail { EXIT_FAIL } else { EXIT_OK }))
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
