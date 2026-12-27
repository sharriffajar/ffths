//! FF-Theseus core library: Ship of Theseus plank registry, `LD_PRELOAD`
//! composer, hull auditor, FFmpeg command interceptor, and CLI router.
//!
//! Zero external dependencies (`std` only) and strictly `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

pub mod audit;
pub mod cli;
pub mod hull;
pub mod planks;

pub use audit::{audit_ffmpeg_args, AuditMatch, AuditReport};
pub use cli::{
    export_dot, export_json, parse_command, Command, ExecOptions, ExportFormat, PreloadOptions,
    StatusOptions, MANIFESTO_TEXT, VERSION_STR,
};
pub use hull::{
    compose_ld_preload, detect_eliminated_runtimes, parse_ld_preload, scan_hull, HullReport,
    PlankReport, PlankStatus, PreloadReport, TheseusScore, TOTAL_FFMPEG_MAP_COMPONENTS,
};
pub use planks::{find_plank, Category, Plank, ReplacementKind, ALL_PLANKS, PLANK_COUNT};
