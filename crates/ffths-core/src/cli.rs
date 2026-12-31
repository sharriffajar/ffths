//! CLI argument parser, JSON/DOT exporters, and manifesto text.

use std::path::PathBuf;

use crate::hull::HullReport;

/// Crate version string.
pub const VERSION_STR: &str = concat!("ffths ", env!("CARGO_PKG_VERSION"));

/// Short manifesto honoring 25 years of FFmpeg history.
pub const MANIFESTO_TEXT: &str = "\
FF-Theseus Manifesto
====================

For 25 years, FFmpeg has been the quiet spine of digital media. Billions of
frames, broadcasts, archives, and streams pass through its C codebase every
day. We do not discard that history; we honor it the way shipwrights honor
a vessel that has sailed every ocean.

One plank at a time.

Through LD_PRELOAD, FF-Theseus swaps individual C libraries for pure-Rust
drop-ins carrying exact SONAME compatibility:
  - No flag day.
  - No broken CLI flags.
  - No C++ stdlib, OpenMP, zlib, FFTW, Vulkan, or font-shaping sprawl where
    pure Rust suffices.

When the final plank is replaced, the ship still sails as ffmpeg, only
lighter, safer, and memory-clean from stem to stern.
";

/// Default workspace root used to discover sibling plank repositories.
pub const DEFAULT_ROOT_DIR: &str = "/root";

fn default_root_dir() -> PathBuf {
    std::env::var_os("FFTHS_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_ROOT_DIR))
}

/// Default staging directory for SONAME symlinks.
pub const DEFAULT_DIST_DIR: &str = "dist";

/// Options for `ffths status` / `ffths hull`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusOptions {
    pub json: bool,
    pub root_dir: PathBuf,
    pub dist_dir: PathBuf,
}

/// Options for `ffths preload`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreloadOptions {
    pub only: Option<Vec<String>>,
    pub root_dir: PathBuf,
    pub dist_dir: PathBuf,
    pub require_staged: bool,
    pub shell_export: bool,
}

/// Options for `ffths exec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOptions {
    pub dry_run: bool,
    pub only: Option<Vec<String>>,
    pub root_dir: PathBuf,
    pub dist_dir: PathBuf,
    pub ffmpeg_bin: String,
    pub ffmpeg_args: Vec<String>,
}

/// Export format for `ffths export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Dot,
}

/// Parsed top-level CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status(StatusOptions),
    Preload(PreloadOptions),
    Audit {
        json: bool,
        ffmpeg_args: Vec<String>,
    },
    Exec(ExecOptions),
    Version,
    Manifesto,
    Export {
        format: ExportFormat,
        root_dir: PathBuf,
        dist_dir: PathBuf,
    },
    Help,
}

/// Parse CLI arguments (excluding argv[0]).
pub fn parse_command(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Status(StatusOptions {
            json: false,
            root_dir: default_root_dir(),
            dist_dir: PathBuf::from(DEFAULT_DIST_DIR),
        }));
    }

    let sub = args[0].as_str();
    let rest = &args[1..];

    match sub {
        "status" | "hull" => {
            let mut json = false;
            let mut root_dir = default_root_dir();
            let mut dist_dir = PathBuf::from(DEFAULT_DIST_DIR);
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--json" => json = true,
                    "--root" => {
                        let v = rest.get(i + 1).ok_or("--root requires a path")?;
                        root_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--dist" => {
                        let v = rest.get(i + 1).ok_or("--dist requires a path")?;
                        dist_dir = PathBuf::from(v);
                        i += 1;
                    }
                    other => return Err(format!("unknown flag for {sub}: {other}")),
                }
                i += 1;
            }
            Ok(Command::Status(StatusOptions {
                json,
                root_dir,
                dist_dir,
            }))
        }
        "preload" => {
            let mut only = None;
            let mut root_dir = default_root_dir();
            let mut dist_dir = PathBuf::from(DEFAULT_DIST_DIR);
            let mut require_staged = false;
            let mut shell_export = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--only" => {
                        let v = rest
                            .get(i + 1)
                            .ok_or("--only requires comma-separated IDs")?;
                        let list: Vec<String> = v
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        only = Some(list);
                        i += 1;
                    }
                    "--root" => {
                        let v = rest.get(i + 1).ok_or("--root requires a path")?;
                        root_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--dist" => {
                        let v = rest.get(i + 1).ok_or("--dist requires a path")?;
                        dist_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--staged-only" => require_staged = true,
                    "--export" => shell_export = true,
                    other => return Err(format!("unknown flag for preload: {other}")),
                }
                i += 1;
            }
            Ok(Command::Preload(PreloadOptions {
                only,
                root_dir,
                dist_dir,
                require_staged,
                shell_export,
            }))
        }
        "audit" => {
            let mut json = false;
            let mut ffmpeg_args = Vec::new();
            let mut after_sep = false;
            for a in rest {
                if !after_sep && a == "--" {
                    after_sep = true;
                    continue;
                }
                if !after_sep && a == "--json" {
                    json = true;
                    continue;
                }
                ffmpeg_args.push(a.clone());
            }
            Ok(Command::Audit { json, ffmpeg_args })
        }
        "exec" => {
            let mut dry_run = false;
            let mut only = None;
            let mut root_dir = default_root_dir();
            let mut dist_dir = PathBuf::from(DEFAULT_DIST_DIR);
            let mut ffmpeg_bin = "ffmpeg".to_string();
            let mut ffmpeg_args = Vec::new();
            let mut i = 0;
            while i < rest.len() {
                let a = rest[i].as_str();
                if a == "--" {
                    ffmpeg_args.extend(rest[i + 1..].iter().cloned());
                    break;
                }
                match a {
                    "--dry-run" => dry_run = true,
                    "--only" => {
                        let v = rest
                            .get(i + 1)
                            .ok_or("--only requires comma-separated IDs")?;
                        let list: Vec<String> = v
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        only = Some(list);
                        i += 1;
                    }
                    "--root" => {
                        let v = rest.get(i + 1).ok_or("--root requires a path")?;
                        root_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--dist" => {
                        let v = rest.get(i + 1).ok_or("--dist requires a path")?;
                        dist_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--ffmpeg" => {
                        let v = rest.get(i + 1).ok_or("--ffmpeg requires a binary path")?;
                        ffmpeg_bin = v.clone();
                        i += 1;
                    }
                    other => {
                        // Treat first unrecognized arg as start of ffmpeg args.
                        ffmpeg_args.push(other.to_string());
                        ffmpeg_args.extend(rest[i + 1..].iter().cloned());
                        break;
                    }
                }
                i += 1;
            }
            Ok(Command::Exec(ExecOptions {
                dry_run,
                only,
                root_dir,
                dist_dir,
                ffmpeg_bin,
                ffmpeg_args,
            }))
        }
        "version" | "--version" | "-V" => Ok(Command::Version),
        "manifesto" => Ok(Command::Manifesto),
        "export" => {
            let mut format = ExportFormat::Json;
            let mut root_dir = default_root_dir();
            let mut dist_dir = PathBuf::from(DEFAULT_DIST_DIR);
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--json" => format = ExportFormat::Json,
                    "--dot" => format = ExportFormat::Dot,
                    "--root" => {
                        let v = rest.get(i + 1).ok_or("--root requires a path")?;
                        root_dir = PathBuf::from(v);
                        i += 1;
                    }
                    "--dist" => {
                        let v = rest.get(i + 1).ok_or("--dist requires a path")?;
                        dist_dir = PathBuf::from(v);
                        i += 1;
                    }
                    other => return Err(format!("unknown flag for export: {other}")),
                }
                i += 1;
            }
            Ok(Command::Export {
                format,
                root_dir,
                dist_dir,
            })
        }
        "help" | "--help" | "-h" => Ok(Command::Help),
        other => Err(format!("unknown command: {other} (try `ffths help`)")),
    }
}

/// Escape a string for safe JSON output.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Export a complete hull report as formatted JSON (zero external crates).
pub fn export_json(report: &HullReport) -> String {
    let mut s = String::with_capacity(8192);
    s.push_str("{\n");
    s.push_str(&format!(
        "  \"root_dir\": \"{}\",\n",
        json_escape(&report.root_dir.to_string_lossy())
    ));
    s.push_str(&format!(
        "  \"dist_dir\": \"{}\",\n",
        json_escape(&report.dist_dir.to_string_lossy())
    ));
    s.push_str("  \"score\": {\n");
    s.push_str(&format!(
        "    \"replaced_planks\": {},\n",
        report.score.replaced_planks
    ));
    s.push_str(&format!(
        "    \"total_map_components\": {},\n",
        report.score.total_map_components
    ));
    s.push_str(&format!(
        "    \"map_coverage_pct\": {:.2},\n",
        report.score.map_coverage_pct
    ));
    s.push_str(&format!(
        "    \"drop_in_total\": {},\n",
        report.score.drop_in_total
    ));
    s.push_str(&format!(
        "    \"drop_in_available\": {},\n",
        report.score.drop_in_available
    ));
    s.push_str(&format!(
        "    \"drop_in_coverage_pct\": {:.2},\n",
        report.score.drop_in_coverage_pct
    ));
    s.push_str(&format!("    \"active\": {},\n", report.score.active_count));
    s.push_str(&format!("    \"staged\": {},\n", report.score.staged_count));
    s.push_str(&format!("    \"built\": {},\n", report.score.built_count));
    s.push_str(&format!(
        "    \"source_only\": {},\n",
        report.score.source_only_count
    ));
    s.push_str(&format!(
        "    \"missing\": {},\n",
        report.score.missing_count
    ));
    s.push_str(&format!(
        "    \"eliminated_dep_entries\": {},\n",
        report.score.eliminated_dep_entries
    ));
    s.push_str("    \"eliminated_c_runtimes\": [");
    for (idx, rt) in report.score.eliminated_c_runtimes.iter().enumerate() {
        if idx > 0 {
            s.push_str(", ");
        }
        s.push_str(&format!("\"{}\"", json_escape(rt)));
    }
    s.push_str("]\n  },\n");

    s.push_str("  \"planks\": [\n");
    for (idx, pr) in report.planks.iter().enumerate() {
        let p = pr.plank;
        s.push_str("    {\n");
        s.push_str(&format!("      \"id\": \"{}\",\n", json_escape(p.id)));
        s.push_str(&format!(
            "      \"repo_dir\": \"{}\",\n",
            json_escape(p.repo_dir)
        ));
        s.push_str(&format!(
            "      \"capi_pkg\": \"{}\",\n",
            json_escape(p.capi_pkg)
        ));
        s.push_str(&format!(
            "      \"soname\": \"{}\",\n",
            json_escape(p.soname)
        ));
        s.push_str(&format!(
            "      \"category\": \"{}\",\n",
            p.category.as_str()
        ));
        s.push_str(&format!(
            "      \"replacement_kind\": \"{}\",\n",
            p.replacement_kind.as_str()
        ));
        s.push_str(&format!(
            "      \"map_node\": \"{}\",\n",
            json_escape(p.map_node)
        ));
        s.push_str(&format!(
            "      \"ffmpeg_surface\": \"{}\",\n",
            json_escape(p.ffmpeg_surface)
        ));
        s.push_str(&format!("      \"status\": \"{}\",\n", pr.status.as_str()));
        match &pr.so_path {
            Some(path) => s.push_str(&format!(
                "      \"so_path\": \"{}\",\n",
                json_escape(&path.to_string_lossy())
            )),
            None => s.push_str("      \"so_path\": null,\n"),
        }
        match pr.so_size_bytes {
            Some(sz) => s.push_str(&format!("      \"so_size_bytes\": {sz},\n")),
            None => s.push_str("      \"so_size_bytes\": null,\n"),
        }
        s.push_str("      \"c_deps_eliminated\": [");
        for (di, dep) in p.c_deps_eliminated.iter().enumerate() {
            if di > 0 {
                s.push_str(", ");
            }
            s.push_str(&format!("\"{}\"", json_escape(dep)));
        }
        s.push_str("]\n    }");
        if idx + 1 < report.planks.len() {
            s.push(',');
        }
        s.push('\n');
    }
    s.push_str("  ]\n}\n");
    s
}

fn dot_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Export the Ship of Theseus plank hull as a Graphviz DOT graph.
pub fn export_dot(report: &HullReport) -> String {
    let mut s = String::with_capacity(4096);
    s.push_str("digraph FFTheseus {\n");
    s.push_str("  rankdir=LR;\n");
    s.push_str("  bgcolor=\"#070709\";\n");
    s.push_str("  node [shape=box, style=\"rounded,filled\", fontname=\"monospace\", fontsize=10, fontcolor=\"#f4f4f5\"];\n");
    s.push_str("  edge [color=\"#3f3f46\"];\n");
    s.push_str("  \"cli-ffmpeg\" [label=\"ffmpeg\\n(cli-ffmpeg)\", fillcolor=\"#18181b\", color=\"#f97316\", penwidth=2];\n");

    for pr in &report.planks {
        let p = pr.plank;
        let fill = match pr.status {
            crate::hull::PlankStatus::Active => "#064e3b",
            crate::hull::PlankStatus::Staged => "#0f766e",
            crate::hull::PlankStatus::Built => "#1e3a8a",
            crate::hull::PlankStatus::SourceOnly => "#27272a",
            crate::hull::PlankStatus::Missing => "#450a0a",
        };
        let pid = dot_escape(p.id);
        let soname = dot_escape(p.soname);
        let status = dot_escape(pr.status.as_str());
        let label = format!("{pid}\\n({soname})\\n{status}");
        s.push_str(&format!(
            "  \"{pid}\" [label=\"{label}\", fillcolor=\"{fill}\", color=\"#52525b\"];\n"
        ));
        s.push_str(&format!("  \"cli-ffmpeg\" -> \"{pid}\";\n"));
    }

    s.push_str("}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::dot_escape;

    #[test]
    fn dot_escape_handles_quotes_slashes_and_control_chars() {
        assert_eq!(dot_escape("a\"b\\c\n\r\t"), "a\\\"b\\\\c\\n\\r\\t");
        assert_eq!(dot_escape("\x00\x1f\x7f"), "\\u0000\\u001f\\u007f");
        assert_eq!(dot_escape("libass.so.9"), "libass.so.9");
    }
}
