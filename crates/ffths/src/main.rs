//! FF-Theseus CLI (`ffths`): incremental `LD_PRELOAD` orchestrator and Ship of
//! Theseus hull auditor for FFmpeg.

#![forbid(unsafe_code)]

use std::env;
use std::process::{self, Command as ProcessCommand};

use ffths_core::cli::json_escape;
use ffths_core::{
    audit_ffmpeg_args, compose_ld_preload, export_dot, export_json, parse_command, scan_hull,
    Command, ExportFormat, HullReport, PlankStatus, MANIFESTO_TEXT, VERSION_STR,
};

struct Color {
    enabled: bool,
}

impl Color {
    fn from_env() -> Self {
        let no_color = env::var_os("NO_COLOR").is_some();
        Self { enabled: !no_color }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }
    fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }
    fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }
    fn blue(&self, text: &str) -> String {
        self.paint("34", text)
    }
    fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }
    fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }
    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }
}

fn print_help() {
    println!(
        "\
{VERSION_STR} - FF-Theseus (Ship of Theseus LD_PRELOAD orchestrator for FFmpeg)

USAGE:
  ffths status [--json] [--root DIR] [--dist DIR]
  ffths hull   [--json] [--root DIR] [--dist DIR]
  ffths preload [--only a,b,c] [--dist DIR] [--root DIR] [--staged-only] [--export]
  ffths audit [--json] [--] <ffmpeg-args...>
  ffths exec [--dry-run] [--only a,b,c] [--dist DIR] [--root DIR] [--ffmpeg BIN] -- <ffmpeg-args...>
  ffths export --json|--dot [--root DIR] [--dist DIR]
  ffths manifesto
  ffths version
  ffths help

ENV:
  NO_COLOR   Disable ANSI colors in terminal output.
  LD_PRELOAD Detected automatically to mark planks ACTIVE."
    );
}

fn print_status(report: &HullReport, c: &Color) {
    println!(
        "{}  {}",
        c.bold("FF-Theseus Hull Auditor"),
        c.dim(VERSION_STR)
    );
    println!(
        "{} {}  {} {}",
        c.dim("root:"),
        report.root_dir.display(),
        c.dim("dist:"),
        report.dist_dir.display()
    );
    println!();

    println!(
        "{:<15} {:<10} {:<11} {:<20} {:<8} {}",
        c.bold("PLANK"),
        c.bold("CATEGORY"),
        c.bold("KIND"),
        c.bold("SONAME"),
        c.bold("STATUS"),
        c.bold("ELIMINATED C DEPS")
    );
    println!("{}", "-".repeat(98));

    for pr in &report.planks {
        let p = pr.plank;
        let status_label = match pr.status {
            PlankStatus::Active => c.green("ACTIVE"),
            PlankStatus::Staged => c.cyan("STAGED"),
            PlankStatus::Built => c.blue("BUILT"),
            PlankStatus::SourceOnly => c.yellow("SOURCE"),
            PlankStatus::Missing => c.red("MISSING"),
        };
        let kind_label = p.replacement_kind.as_str();
        let deps = p.c_deps_eliminated.join(", ");
        println!(
            "{:<15} {:<10} {:<11} {:<20} {:<8} {}",
            p.id,
            p.category.as_str(),
            kind_label,
            p.soname,
            status_label,
            deps
        );
    }

    let s = &report.score;
    println!();
    println!("{}", c.bold("Theseus Replacement Score"));
    println!(
        "  Planks shipped : {}/{} ({:.1}% of 80 FFmpeg map components)",
        c.green(&s.replaced_planks.to_string()),
        s.total_map_components,
        s.map_coverage_pct
    );
    println!(
        "  Drop-in .so    : {}/{} available ({:.1}%)",
        c.cyan(&s.drop_in_available.to_string()),
        s.drop_in_total,
        s.drop_in_coverage_pct
    );
    println!(
        "  Hull states    : active={} staged={} built={} source={} missing={}",
        s.active_count, s.staged_count, s.built_count, s.source_only_count, s.missing_count
    );
    println!(
        "  C deps tracked : {} unique entries ({} heavy runtime families)",
        s.eliminated_dep_entries,
        s.eliminated_c_runtimes.len()
    );
    if !s.eliminated_c_runtimes.is_empty() {
        println!("  Runtimes out   : {}", s.eliminated_c_runtimes.join(", "));
    }
    if !report.current_preload.missing.is_empty() {
        println!(
            "  {} missing LD_PRELOAD entries: {}",
            c.red("WARN"),
            report.current_preload.missing.join(", ")
        );
    }
}

fn validate_preload_value(preload: &ffths_core::PreloadReport) -> Result<String, String> {
    if preload.entries.iter().any(|p| p.contains(':')) {
        return Err("LD_PRELOAD entry path contains ':' delimiter".into());
    }
    let val = preload.as_env_value();
    if val.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("LD_PRELOAD path contains forbidden control character or whitespace".into());
    }
    Ok(val)
}

fn run() -> Result<i32, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = parse_command(&args)?;
    let c = Color::from_env();

    match cmd {
        Command::Help => {
            print_help();
            Ok(0)
        }
        Command::Version => {
            println!("{VERSION_STR}");
            Ok(0)
        }
        Command::Manifesto => {
            print!("{MANIFESTO_TEXT}");
            Ok(0)
        }
        Command::Status(opts) => {
            let report = scan_hull(&opts.root_dir, &opts.dist_dir);
            if opts.json {
                print!("{}", export_json(&report));
            } else {
                print_status(&report, &c);
            }
            Ok(0)
        }
        Command::Preload(opts) => {
            let report = scan_hull(&opts.root_dir, &opts.dist_dir);
            let preload = compose_ld_preload(&report, opts.only.as_deref(), opts.require_staged);
            if !preload.missing.is_empty() {
                eprintln!(
                    "ffths: warning: missing requested planks: {}",
                    preload.missing.join(", ")
                );
            }
            let val = validate_preload_value(&preload)?;
            if opts.shell_export {
                let escaped = val.replace('\'', "'\\''");
                println!("export LD_PRELOAD='{escaped}'");
            } else {
                println!("LD_PRELOAD={val}");
            }
            Ok(0)
        }
        Command::Audit { json, ffmpeg_args } => {
            let audit = audit_ffmpeg_args(&ffmpeg_args);
            if json {
                let mut out = String::from("{\n  \"matches\": [\n");
                for (i, m) in audit.matches.iter().enumerate() {
                    out.push_str(&format!(
                        "    {{\"plank\": \"{}\", \"soname\": \"{}\", \"flag\": \"{}\", \"token\": \"{}\", \"reason\": \"{}\"}}",
                        json_escape(m.plank.id),
                        json_escape(m.plank.soname),
                        json_escape(&m.flag),
                        json_escape(&m.token),
                        json_escape(&m.reason),
                    ));
                    if i + 1 < audit.matches.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str("  ]\n}\n");
                print!("{out}");
            } else if audit.matches.is_empty() {
                println!("No FF-Theseus planks matched for this command.");
            } else {
                println!(
                    "{} ({} match(es), {} plank(s)):",
                    c.bold("FF-Theseus Command Audit"),
                    audit.matches.len(),
                    audit.unique_planks.len()
                );
                for m in &audit.matches {
                    println!(
                        "  {} {:<14} {:<18} via {} {} ({})",
                        c.green("*"),
                        c.bold(m.plank.id),
                        c.cyan(m.plank.soname),
                        m.flag,
                        m.token,
                        m.reason
                    );
                }
            }
            Ok(0)
        }
        Command::Exec(opts) => {
            if opts.ffmpeg_args.is_empty() {
                return Err("exec requires ffmpeg arguments (use `-- <ffmpeg-args...>`)".into());
            }
            let report = scan_hull(&opts.root_dir, &opts.dist_dir);
            let preload = compose_ld_preload(&report, opts.only.as_deref(), false);
            if !preload.missing.is_empty() {
                eprintln!(
                    "ffths: warning: missing requested planks: {}",
                    preload.missing.join(", ")
                );
            }
            let preload_val = validate_preload_value(&preload)?;
            let audit = audit_ffmpeg_args(&opts.ffmpeg_args);

            let merged = if !preload_val.is_empty() {
                match std::env::var("LD_PRELOAD") {
                    Ok(existing) if !existing.trim().is_empty() => {
                        let invalid = existing
                            .chars()
                            .any(|ch| ch.is_control() || ch.is_whitespace());
                        if invalid {
                            return Err(
                                "existing LD_PRELOAD contains control or whitespace characters"
                                    .to_owned(),
                            );
                        }
                        format!("{preload_val}:{existing}")
                    }
                    _ => preload_val,
                }
            } else {
                String::new()
            };

            if opts.dry_run {
                let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
                let quoted_args: Vec<String> = opts.ffmpeg_args.iter().map(|a| quote(a)).collect();
                println!(
                    "{} LD_PRELOAD={} {} {}",
                    c.bold("[dry-run]"),
                    quote(&merged),
                    quote(&opts.ffmpeg_bin),
                    quoted_args.join(" ")
                );
                if !audit.unique_planks.is_empty() {
                    let names: Vec<&str> = audit.unique_planks.iter().map(|p| p.id).collect();
                    println!("intercepted planks: {}", names.join(", "));
                }
                return Ok(0);
            }

            let mut proc_cmd = ProcessCommand::new(&opts.ffmpeg_bin);
            if !merged.is_empty() {
                proc_cmd.env("LD_PRELOAD", &merged);
            }
            proc_cmd.args(&opts.ffmpeg_args);
            let status = proc_cmd
                .status()
                .map_err(|e| format!("failed to spawn {}: {e}", opts.ffmpeg_bin))?;
            Ok(status.code().unwrap_or(1))
        }
        Command::Export {
            format,
            root_dir,
            dist_dir,
        } => {
            let report = scan_hull(&root_dir, &dist_dir);
            match format {
                ExportFormat::Json => print!("{}", export_json(&report)),
                ExportFormat::Dot => print!("{}", export_dot(&report)),
            }
            Ok(0)
        }
    }
}

fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("ffths error: {err}");
            process::exit(2);
        }
    }
}
