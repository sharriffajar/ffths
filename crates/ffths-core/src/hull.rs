//! `LD_PRELOAD` composer, filesystem hull scanner, and Theseus Replacement
//! Score calculator.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::planks::{contains_ascii_ci, Plank, ReplacementKind, ALL_PLANKS, PLANK_COUNT};

/// Reference denominator from the 80-component FFmpeg architecture map.
pub const TOTAL_FFMPEG_MAP_COMPONENTS: usize = 80;

/// Known heavy C/C++/TLS/OpenMP/font runtime families tracked for elimination.
pub const TRACKED_RUNTIMES: &[&str] = &[
    "libstdc++.so.6",
    "libgomp.so.1",
    "libz.so.1",
    "libfftw3",
    "libvulkan",
    "liblcms2",
    "OpenSSL/GnuTLS",
    "mbedtls",
    "FreeType",
    "HarfBuzz",
    "FriBidi",
    "Fontconfig",
];

/// Current build/staging status of a plank on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlankStatus {
    /// Currently present in the active `LD_PRELOAD` environment variable.
    Active,
    /// Staged as a SONAME symlink/file inside the target `dist/` directory.
    Staged,
    /// Compiled `.so` found under `<root>/<repo_dir>/target/release/`.
    Built,
    /// Repository directory exists on disk, but no release `.so` was found.
    SourceOnly,
    /// Repository directory was not found under the workspace root.
    Missing,
}

impl PlankStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "ACTIVE",
            Self::Staged => "STAGED",
            Self::Built => "BUILT",
            Self::SourceOnly => "SOURCE",
            Self::Missing => "MISSING",
        }
    }

    pub const fn has_artifact(self) -> bool {
        matches!(self, Self::Active | Self::Staged | Self::Built)
    }
}

/// Per-plank inspection result.
#[derive(Debug, Clone)]
pub struct PlankReport {
    pub plank: &'static Plank,
    pub status: PlankStatus,
    pub repo_path: PathBuf,
    pub so_path: Option<PathBuf>,
    pub staged_path: Option<PathBuf>,
    pub so_size_bytes: Option<u64>,
}

/// Parsed and validated `LD_PRELOAD` list.
#[derive(Debug, Clone, Default)]
pub struct PreloadReport {
    pub entries: Vec<String>,
    pub missing: Vec<String>,
    pub duplicates_removed: usize,
    pub matched_planks: Vec<&'static str>,
}

impl PreloadReport {
    /// Render as a colon-separated `LD_PRELOAD` value.
    pub fn as_env_value(&self) -> String {
        self.entries.join(":")
    }
}

/// Aggregate Ship of Theseus replacement metrics.
#[derive(Debug, Clone)]
pub struct TheseusScore {
    pub replaced_planks: usize,
    pub total_map_components: usize,
    pub map_coverage_pct: f64,
    pub drop_in_total: usize,
    pub drop_in_available: usize,
    pub drop_in_coverage_pct: f64,
    pub built_count: usize,
    pub staged_count: usize,
    pub active_count: usize,
    pub source_only_count: usize,
    pub missing_count: usize,
    pub eliminated_c_runtimes: Vec<&'static str>,
    pub eliminated_dep_entries: usize,
}

/// Complete hull audit report.
#[derive(Debug, Clone)]
pub struct HullReport {
    pub root_dir: PathBuf,
    pub dist_dir: PathBuf,
    pub planks: Vec<PlankReport>,
    pub score: TheseusScore,
    pub current_preload: PreloadReport,
}

/// Parse an `LD_PRELOAD` string cleanly, deduplicating entries while preserving
/// first-seen SONAME order and flagging missing file paths.
pub fn parse_ld_preload(raw: &str) -> PreloadReport {
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut missing = Vec::new();
    let mut duplicates_removed = 0usize;
    let mut matched_planks = Vec::new();
    let mut matched_mask = 0u64;

    for part in raw.split([':', ' ']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !seen.insert(trimmed) {
            duplicates_removed += 1;
            continue;
        }
        if !Path::new(trimmed).exists() {
            missing.push(trimmed.to_string());
            continue;
        }
        let fname = Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(trimmed);
        for (idx, plank) in ALL_PLANKS.iter().enumerate() {
            if idx >= 64 || !plank.has_soname() || (matched_mask & (1u64 << idx)) != 0 {
                continue;
            }
            if matches_plank_so_filename(fname, plank) {
                matched_mask |= 1u64 << idx;
                matched_planks.push(plank.id);
            }
        }
        entries.push(trimmed.to_string());
    }

    PreloadReport {
        entries,
        missing,
        duplicates_removed,
        matched_planks,
    }
}

fn matches_plank_so_filename(fname: &str, plank: &Plank) -> bool {
    if fname == plank.soname {
        return true;
    }
    if let Some(stem) = plank.capi_pkg.strip_suffix("-capi") {
        // Check `lib<stem>_capi.so` without allocating.
        if let Some(rest) = fname.strip_prefix("lib") {
            if let Some(mid) = rest.strip_suffix("_capi.so") {
                if eq_ignore_dash_underscore(mid, stem) {
                    return true;
                }
            }
        }
    }
    if let Some(rest) = fname.strip_prefix("lib") {
        if let Some(after_id) = rest.strip_prefix(plank.id) {
            if after_id.starts_with(".so") {
                return true;
            }
        }
    }
    false
}

fn eq_ignore_dash_underscore(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).all(|(x, y)| {
        let nx = if x == b'-' { b'_' } else { x };
        let ny = if y == b'-' { b'_' } else { y };
        nx == ny
    })
}

/// Detect eliminated heavy C/C++/TLS/OpenMP/font runtime families across the
/// supplied planks.
pub fn detect_eliminated_runtimes(planks: &[&Plank]) -> Vec<&'static str> {
    let mut found = Vec::new();
    for runtime in TRACKED_RUNTIMES {
        let hit = planks.iter().any(|p| {
            p.c_deps_eliminated
                .iter()
                .any(|d| contains_ascii_ci(d, runtime) || contains_ascii_ci(runtime, d))
        });
        if hit {
            found.push(*runtime);
        }
    }
    found
}

/// Scan the local workspace root (e.g. `/root`) and staging `dist/` directory.
pub fn scan_hull(root_dir: &Path, dist_dir: &Path) -> HullReport {
    let raw_preload = env::var("LD_PRELOAD").unwrap_or_default();
    let current_preload = parse_ld_preload(&raw_preload);
    scan_hull_with_preload(root_dir, dist_dir, current_preload)
}

/// Scan the local workspace root using an explicit `PreloadReport`.
pub fn scan_hull_with_preload(
    root_dir: &Path,
    dist_dir: &Path,
    current_preload: PreloadReport,
) -> HullReport {
    let mut reports = Vec::with_capacity(PLANK_COUNT);
    let mut active_count = 0usize;
    let mut staged_count = 0usize;
    let mut built_count = 0usize;
    let mut source_only_count = 0usize;
    let mut missing_count = 0usize;
    let mut drop_in_total = 0usize;
    let mut drop_in_available = 0usize;
    let mut dep_set = BTreeSet::new();
    let mut all_plank_refs = Vec::with_capacity(PLANK_COUNT);

    for plank in &ALL_PLANKS {
        all_plank_refs.push(plank);
        for dep in plank.c_deps_eliminated {
            dep_set.insert(*dep);
        }
        if plank.replacement_kind == ReplacementKind::DropIn {
            drop_in_total += 1;
        }

        let repo_path = root_dir.join(plank.repo_dir);
        let staged_candidate = if plank.has_soname() {
            let p = dist_dir.join(plank.soname);
            if p.exists() {
                Some(p)
            } else {
                None
            }
        } else {
            None
        };

        let built_candidate = find_built_so(&repo_path, plank);
        let so_path = staged_candidate.clone().or_else(|| built_candidate.clone());
        let so_size_bytes = so_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len());

        let is_active = current_preload.matched_planks.contains(&plank.id);
        let status = if is_active {
            active_count += 1;
            PlankStatus::Active
        } else if staged_candidate.is_some() {
            staged_count += 1;
            PlankStatus::Staged
        } else if built_candidate.is_some() {
            built_count += 1;
            PlankStatus::Built
        } else if repo_path.is_dir() {
            source_only_count += 1;
            PlankStatus::SourceOnly
        } else {
            missing_count += 1;
            PlankStatus::Missing
        };

        if plank.replacement_kind == ReplacementKind::DropIn && status.has_artifact() {
            drop_in_available += 1;
        }

        reports.push(PlankReport {
            plank,
            status,
            repo_path,
            so_path,
            staged_path: staged_candidate,
            so_size_bytes,
        });
    }

    let replaced_planks = ALL_PLANKS
        .iter()
        .filter(|p| root_dir.join(p.repo_dir).is_dir())
        .count();
    let map_coverage_pct = (replaced_planks as f64 / TOTAL_FFMPEG_MAP_COMPONENTS as f64) * 100.0;
    let drop_in_coverage_pct = if drop_in_total > 0 {
        (drop_in_available as f64 / drop_in_total as f64) * 100.0
    } else {
        0.0
    };
    let eliminated_c_runtimes = detect_eliminated_runtimes(&all_plank_refs);

    let score = TheseusScore {
        replaced_planks,
        total_map_components: TOTAL_FFMPEG_MAP_COMPONENTS,
        map_coverage_pct,
        drop_in_total,
        drop_in_available,
        drop_in_coverage_pct,
        built_count,
        staged_count,
        active_count,
        source_only_count,
        missing_count,
        eliminated_c_runtimes,
        eliminated_dep_entries: dep_set.len(),
    };

    HullReport {
        root_dir: root_dir.to_path_buf(),
        dist_dir: dist_dir.to_path_buf(),
        planks: reports,
        score,
        current_preload,
    }
}

fn find_built_so(repo_path: &Path, plank: &Plank) -> Option<PathBuf> {
    if !plank.has_soname() {
        return None;
    }
    let rel = repo_path.join("target").join("release");
    if !rel.is_dir() {
        return None;
    }
    // 1. Exact SONAME match
    let exact = rel.join(plank.soname);
    if exact.is_file() {
        return Some(exact);
    }
    // 2. Unversioned SONAME stem (e.g. libass.so)
    if let Some(idx) = plank.soname.find(".so") {
        let base = &plank.soname[..idx + 3];
        let base_path = rel.join(base);
        if base_path.is_file() {
            return Some(base_path);
        }
    }
    // 3. Crate cdylib name (e.g. libsubrs_capi.so)
    let capi = rel.join(plank.capi_so_stem());
    if capi.is_file() {
        return Some(capi);
    }
    None
}

/// Compose an `LD_PRELOAD` value from staged/built planks in deterministic
/// registry SONAME order, optionally filtered to a specific list of plank IDs.
pub fn compose_ld_preload(
    report: &HullReport,
    only: Option<&[String]>,
    require_staged: bool,
) -> PreloadReport {
    let mut entries = Vec::new();
    let mut matched_planks = Vec::new();
    let mut missing = Vec::new();

    for pr in &report.planks {
        if !pr.plank.has_soname() {
            continue;
        }
        if let Some(filter) = only {
            let wanted = filter.iter().any(|f| {
                let q = f.trim();
                pr.plank.id.eq_ignore_ascii_case(q)
                    || pr.plank.soname.eq_ignore_ascii_case(q)
                    || pr.plank.repo_dir.eq_ignore_ascii_case(q)
                    || pr.plank.map_node.eq_ignore_ascii_case(q)
            });
            if !wanted {
                continue;
            }
        } else if pr.plank.replacement_kind != ReplacementKind::DropIn {
            // By default, only include drop-in SONAME libraries when composing LD_PRELOAD.
            continue;
        }

        let candidate = if require_staged {
            pr.staged_path.as_ref()
        } else {
            pr.staged_path.as_ref().or(pr.so_path.as_ref())
        };

        if let Some(path) = candidate {
            let s = path.to_string_lossy().to_string();
            if !entries.contains(&s) {
                entries.push(s);
                matched_planks.push(pr.plank.id);
            }
        } else if only.is_some() {
            missing.push(format!("{}:{}", pr.plank.id, pr.plank.soname));
        }
    }

    PreloadReport {
        entries,
        missing,
        duplicates_removed: 0,
        matched_planks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plank_status_has_artifact_contract() {
        assert!(PlankStatus::Active.has_artifact());
        assert!(PlankStatus::Staged.has_artifact());
        assert!(PlankStatus::Built.has_artifact());
        assert!(!PlankStatus::SourceOnly.has_artifact());
        assert!(!PlankStatus::Missing.has_artifact());
    }

    #[test]
    fn parse_preload_deduplicates_and_tracks_missing() {
        let raw = "/nonexistent/a.so:/nonexistent/a.so: :";
        let report = parse_ld_preload(raw);
        assert!(report.entries.is_empty());
        assert_eq!(report.duplicates_removed, 1);
        assert_eq!(report.missing.len(), 1);
        assert!(report.matched_planks.is_empty());
    }
}
