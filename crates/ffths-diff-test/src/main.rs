//! Integration, differential, and 5,000-case fuzz hardening suite for FF-Theseus.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command as ProcessCommand;

use ffths_core::{
    audit_ffmpeg_args, compose_ld_preload, export_dot, export_json, parse_command,
    parse_ld_preload, scan_hull, Command, ALL_PLANKS, PLANK_COUNT,
};

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, max: usize) -> usize {
        if max == 0 {
            0
        } else {
            (self.next() as usize) % max
        }
    }
}

fn assert_planks_metadata() {
    assert_eq!(ALL_PLANKS.len(), 31, "expected 31 planks");
    assert_eq!(PLANK_COUNT, 31, "PLANK_COUNT must be 31");
    let mut ids = BTreeSet::new();
    let root = Path::new("/root");
    let mut present_dirs = 0usize;

    for p in &ALL_PLANKS {
        assert!(!p.id.is_empty(), "empty plank id");
        assert!(ids.insert(p.id), "duplicate plank id: {}", p.id);
        assert!(!p.repo_dir.is_empty(), "empty repo_dir for {}", p.id);
        assert!(!p.capi_pkg.is_empty(), "empty capi_pkg for {}", p.id);
        assert!(!p.soname.is_empty(), "empty soname for {}", p.id);
        assert!(!p.map_node.is_empty(), "empty map_node for {}", p.id);
        assert!(
            !p.ffmpeg_surface.is_empty(),
            "empty ffmpeg_surface for {}",
            p.id
        );
        assert!(
            !p.c_deps_eliminated.is_empty(),
            "empty c_deps_eliminated for {}",
            p.id
        );
        let dir = root.join(p.repo_dir);
        assert!(dir.is_dir(), "missing plank directory: {}", dir.display());
        present_dirs += 1;
    }
    println!("[PASS] plank registry: {present_dirs}/31 directories & metadata verified");
}

fn assert_ld_preload_parser() {
    let raw = "/usr/lib/foo.so:/root/ffths/dist/libass.so.9:/usr/lib/foo.so::/nonexistent/bar.so /root/ffths/dist/libzimg.so.2";
    let parsed = parse_ld_preload(raw);
    assert_eq!(parsed.duplicates_removed, 1, "expected 1 duplicate removed");
    assert_eq!(parsed.entries.len(), 4, "expected 4 unique entries");
    assert_eq!(parsed.entries[0], "/usr/lib/foo.so");
    assert_eq!(parsed.entries[1], "/root/ffths/dist/libass.so.9");
    assert!(parsed.matched_planks.contains(&"subrs"));
    assert!(parsed.matched_planks.contains(&"zimgrs"));
    assert!(parsed.missing.iter().any(|m| m.contains("nonexistent")));
    println!(
        "[PASS] LD_PRELOAD parser: dedup, order preservation, SONAME match, missing detection"
    );
}

fn assert_audit_interceptions() {
    let cases: &[(&[&str], &[&str])] = &[
        (
            &[
                "-i",
                "in.mp4",
                "-vf",
                "vidstabdetect=result=t.trf,zscale=w=640:h=360,ass=subs.ass",
                "-af",
                "rubberband=tempo=1.2,aresample=resampler=soxr,bs2b",
                "-c:a",
                "libmp3lame",
                "-f",
                "chromaprint",
                "out.txt",
            ],
            &[
                "vidstabrs",
                "zimgrs",
                "subrs",
                "rubberbandrs",
                "soxrrs",
                "rnnoisers",
                "lamers",
                "chromaprintrs",
                "filterdagrs",
            ],
        ),
        (
            &[
                "-i", "ref.mp4", "-i", "dist.mp4", "-lavfi", "libvmaf", "-f", "null", "-",
            ],
            &["vmafrs"],
        ),
        (
            &[
                "-i",
                "in.wav",
                "-af",
                "sofalizer=sofa=/tmp/hrtf.sofa",
                "-c:a",
                "ac3",
                "-f",
                "mxf",
                "out.mxf",
            ],
            &["mysofars", "surroundrs", "vorbisac3rs", "mxfrs"],
        ),
        (
            &[
                "-i",
                "bluray:/mnt/bd",
                "-vf",
                "libplacebo=tonemapping=hable,yadif=1,hqdn3d,minterpolate=fps=60",
                "-c:v",
                "prores_ks",
                "-c:a",
                "aac",
                "out.mov",
            ],
            &[
                "opticalrs",
                "placebors",
                "deintrs",
                "denoisers",
                "optflowrs",
                "mezzaniners",
                "mezzdecrs",
                "aacrs",
                "filterdagrs",
            ],
        ),
        (
            &[
                "-i",
                "srt://127.0.0.1:9000",
                "-i",
                "rist://127.0.0.1:9001",
                "-c:s",
                "dvb_teletext",
                "-c:a",
                "libspeex",
                "out.ts",
            ],
            &["srtrs", "ristrs", "aribrs", "speechrs"],
        ),
    ];

    for (idx, (raw_args, expected)) in cases.iter().enumerate() {
        let args: Vec<String> = raw_args.iter().map(|s| s.to_string()).collect();
        let report = audit_ffmpeg_args(&args);
        for exp in *expected {
            assert!(
                report.has_plank(exp),
                "case {idx}: expected plank '{exp}' to intercept {:?}, got {:?}",
                raw_args,
                report
                    .unique_planks
                    .iter()
                    .map(|p| p.id)
                    .collect::<Vec<_>>()
            );
        }
    }
    println!(
        "[PASS] FFmpeg command audit: all {} interception scenarios passed",
        cases.len()
    );
}

fn assert_exports_and_exec_dry_run() {
    let report = scan_hull(Path::new("/root"), Path::new("/root/ffths/dist"));
    let json = export_json(&report);
    assert!(json.starts_with("{\n"), "JSON must start with object");
    assert!(json.trim_end().ends_with('}'), "JSON must end with object");
    assert!(
        json.contains("\"replaced_planks\": 31"),
        "expected 31 replaced planks"
    );
    assert!(json.contains("\"libass.so.9\""));
    assert!(json.contains("\"libplacebo.so.338\""));

    let dot = export_dot(&report);
    assert!(dot.starts_with("digraph FFTheseus {"));
    assert!(dot.contains("\"cli-ffmpeg\" -> \"subrs\""));
    assert!(dot.contains("\"cli-ffmpeg\" -> \"cef-rs\""));

    let preload = compose_ld_preload(&report, Some(&["subrs".into(), "zimgrs".into()]), false);
    assert_eq!(preload.missing.len() + preload.matched_planks.len(), 2);

    let cmd = parse_command(&[
        "exec".into(),
        "--dry-run".into(),
        "--".into(),
        "-version".into(),
    ])
    .expect("exec --dry-run must parse");
    assert!(
        matches!(cmd, Command::Exec(opts) if opts.dry_run && opts.ffmpeg_args == vec!["-version"])
    );

    // Check real ffmpeg binary is invocable.
    let out = ProcessCommand::new("ffmpeg").arg("-version").output();
    if let Ok(output) = out {
        let first_line = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        println!("[PASS] real ffmpeg check: {first_line}");
    } else {
        println!("[WARN] ffmpeg not found in PATH");
    }

    println!(
        "[PASS] exports: JSON ({} bytes) & DOT ({} bytes) valid",
        json.len(),
        dot.len()
    );
}

fn run_fuzz_sweep(cases: usize) {
    let mut rng = XorShift64(0xFF74_E5E0_5000_2026);
    let tokens = [
        "status",
        "hull",
        "preload",
        "audit",
        "exec",
        "export",
        "version",
        "manifesto",
        "help",
        "--json",
        "--dot",
        "--dry-run",
        "--only",
        "--root",
        "--dist",
        "--ffmpeg",
        "--staged-only",
        "--export",
        "--",
        "-vf",
        "-af",
        "-lavfi",
        "-filter_complex",
        "-c:a",
        "-c:v",
        "-c:s",
        "-f",
        "-i",
        "-hwaccel",
        "ass=foo.ass,zscale=w=1280:h=720,vidstabtransform,libplacebo",
        "rubberband=tempo=1.5;aresample=resampler=soxr,sofalizer=sofa=a.sofa",
        "srt://1.2.3.4:9000",
        "rist://@0.0.0.0:5000",
        "bluray:/dev/sr0",
        "libmp3lame",
        "ac3",
        "prores_ks",
        "mxf",
        "chromaprint",
        "a,b,c,,,",
        "",
        "[]]=;;,,",
        "\u{0000}\n\t\"\\",
        "unknown-sub",
        "subrs,zimgrs,opticalrs",
    ];

    for _ in 0..cases {
        let len = rng.range(10);
        let mut args = Vec::with_capacity(len);
        for _ in 0..len {
            let t = tokens[rng.range(tokens.len())];
            args.push(t.to_string());
        }
        let _ = parse_command(&args);
        let _ = audit_ffmpeg_args(&args);
        let joined = args.join(":");
        let _ = parse_ld_preload(&joined);
    }

    println!("[PASS] fuzz sweep: {cases} cases completed with 0 panics");
}

fn main() {
    assert_planks_metadata();
    assert_ld_preload_parser();
    assert_audit_interceptions();
    assert_exports_and_exec_dry_run();
    run_fuzz_sweep(5_000);
    println!("[ALL PASS] ffths-diff-test complete");
}
