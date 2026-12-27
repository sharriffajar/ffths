//! Dry-run FFmpeg command parser and plank interceptor.
//!
//! Parses `-vf`, `-af`, `-lavfi`, `-filter_complex`, `-c:a`, `-acodec`,
//! `-c:v`, `-vcodec`, `-f`, and URL protocols (`srt://`, `rist://`, `bluray://`)
//! without panicking on arbitrary or malformed inputs.

use std::collections::BTreeSet;

use crate::planks::{find_plank, Plank};

/// A single interception hit linking an FFmpeg flag/token to a Rust plank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditMatch {
    pub plank: &'static Plank,
    pub flag: String,
    pub token: String,
    pub reason: String,
}

/// Complete audit result for an FFmpeg argument list.
#[derive(Debug, Clone, Default)]
pub struct AuditReport {
    pub args: Vec<String>,
    pub matches: Vec<AuditMatch>,
    pub unique_planks: Vec<&'static Plank>,
}

impl AuditReport {
    /// Returns true if the given plank ID was matched.
    pub fn has_plank(&self, id: &str) -> bool {
        self.unique_planks
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(id))
    }
}

/// Audit a slice of FFmpeg CLI arguments (with or without leading `ffmpeg`).
pub fn audit_ffmpeg_args(args: &[String]) -> AuditReport {
    let mut matches = Vec::new();
    let mut seen_pairs = BTreeSet::new();
    let mut seen_planks = BTreeSet::new();
    let mut unique_planks = Vec::new();

    let mut push_match = |plank_id: &str, flag: &str, token: &str, reason: &str| {
        if let Some(plank) = find_plank(plank_id) {
            let key = (plank.id, token.to_ascii_lowercase());
            if seen_pairs.insert(key) {
                matches.push(AuditMatch {
                    plank,
                    flag: flag.to_string(),
                    token: token.to_string(),
                    reason: reason.to_string(),
                });
            }
            if seen_planks.insert(plank.id) {
                unique_planks.push(plank);
            }
        }
    };

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-vf" | "-filter:v" | "-af" | "-filter:a" | "-lavfi" | "-filter_complex" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_filtergraph(arg, val, &mut push_match);
                    i += 1;
                }
            }
            "-c:a" | "-acodec" | "-codec:a" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_audio_codec(arg, val, &mut push_match);
                    i += 1;
                }
            }
            "-c:v" | "-vcodec" | "-codec:v" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_video_codec(arg, val, &mut push_match);
                    i += 1;
                }
            }
            "-c:s" | "-scodec" | "-codec:s" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_subtitle_codec(arg, val, &mut push_match);
                    i += 1;
                }
            }
            "-f" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_format(arg, val, &mut push_match);
                    i += 1;
                }
            }
            "-hwaccel" => {
                if let Some(val) = args.get(i + 1) {
                    push_match("hwaccelrs", arg, val, "hardware accel context");
                    i += 1;
                }
            }
            "-i" => {
                if let Some(val) = args.get(i + 1) {
                    inspect_url(arg, val, &mut push_match);
                    i += 1;
                }
            }
            _ => {
                // Also inspect bare output/input URLs or filter-like tokens.
                inspect_url("arg", arg, &mut push_match);
            }
        }
        i += 1;
    }

    AuditReport {
        args: args.to_vec(),
        matches,
        unique_planks,
    }
}

fn inspect_filtergraph(flag: &str, graph: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    // Split on filter separators (comma, semicolon) and strip options after '='.
    // Also strip leading/trailing stream pad labels like `[0:v]`.
    for segment in graph.split([',', ';']) {
        let mut s = segment.trim();
        while let Some(pos) = s.find(']') {
            s = s[pos + 1..].trim();
        }
        if let Some(pos) = s.find('[') {
            s = s[..pos].trim();
        }
        let name_raw = s.split('=').next().unwrap_or("").trim();
        let name = name_raw.to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }

        // If complex filtergraph with multiple stages, also note filterdagrs.
        match name.as_str() {
            "ass" | "subtitles" => push("subrs", flag, name_raw, "ASS/SSA subtitle filter"),
            "libvmaf" => push("vmafrs", flag, name_raw, "VMAF quality filter"),
            "zscale" => push("zimgrs", flag, name_raw, "HDR colorspace/scale filter"),
            "vidstabdetect" | "vidstabtransform" => {
                push("vidstabrs", flag, name_raw, "2-pass video stabilization")
            }
            "rubberband" => push("rubberbandrs", flag, name_raw, "time-stretch / pitch-shift"),
            "sofalizer" => push("mysofars", flag, name_raw, "HRTF / SOFA spatial audio"),
            "bs2b" | "arnndn" => push("rnnoisers", flag, name_raw, "audio restoration / bs2b"),
            "libplacebo" => push("placebors", flag, name_raw, "HDR tone/gamut mapping"),
            "yadif" | "bwdif" | "estdif" => push("deintrs", flag, name_raw, "video deinterlacer"),
            "hqdn3d" | "nlmeans" | "bm3d" => push(
                "denoisers",
                flag,
                name_raw,
                "spatial/temporal video denoiser",
            ),
            "minterpolate" => push("optflowrs", flag, name_raw, "optical flow interpolation"),
            "aresample" => {
                if s.to_ascii_lowercase().contains("soxr") {
                    push(
                        "soxrrs",
                        flag,
                        "aresample=soxr",
                        "SoX high-quality resampler",
                    );
                }
            }
            "scale" | "format" => {
                let low = s.to_ascii_lowercase();
                if low.contains("p010")
                    || low.contains("p016")
                    || low.contains("v210")
                    || low.contains("ayuv")
                    || low.contains("rgb48")
                {
                    push("pixfmtrs", flag, name_raw, "exotic pixel format conversion");
                }
            }
            _ => {}
        }
    }

    if graph.contains(';') || graph.matches(',').count() >= 2 {
        push("filterdagrs", flag, "graph", "multi-stage filter DAG");
    }
}

fn inspect_audio_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "libmp3lame" | "mp3" => push("lamers", flag, val, "MP3 encoder"),
        "aac" | "libfdk_aac" => push("aacrs", flag, val, "AAC encoder"),
        "ac3" | "eac3" | "dca" | "dts" | "mlp" | "truehd" => {
            push("surroundrs", flag, val, "surround audio codec");
            if low == "ac3" {
                push("vorbisac3rs", flag, val, "AC-3 audio encoder");
            }
        }
        "libvorbis" | "vorbis" => push("vorbisac3rs", flag, val, "Vorbis audio encoder"),
        "libspeex" | "speex" | "libopencore_amrnb" | "libopencore_amrwb" | "amr_nb" | "amr_wb"
        | "libcodec2" | "codec2" => {
            push("speechrs", flag, val, "speech codec");
        }
        _ => {}
    }
}

fn inspect_video_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "ffv1" | "prores" | "prores_ks" | "prores_aw" | "utvideo" => {
            push("mezzaniners", flag, val, "mezzanine video encoder");
            push("mezzdecrs", flag, val, "mezzanine video decoder");
        }
        "dnxhd" | "dnxhr" => {
            push("mezzdecrs", flag, val, "DNxHD/DNxHR mezzanine decoder");
        }
        _ if low.contains("nvenc") || low.contains("vaapi") || low.contains("qsv") => {
            push("hwaccelrs", flag, val, "hardware video codec");
        }
        _ => {}
    }
}

fn inspect_subtitle_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "ass" | "ssa" => push("subrs", flag, val, "ASS/SSA subtitle codec"),
        "hdmv_pgs_subtitle" | "pgssub" | "dvb_subtitle" | "dvbsub" | "dvd_subtitle" | "dvdsub" => {
            push("bitmapsbrs", flag, val, "bitmap subtitle decoder")
        }
        "dvb_teletext" | "libzvbi_teletextdec" | "arib_caption" | "libaribb24" => {
            push("aribrs", flag, val, "Teletext / ARIB broadcast caption")
        }
        _ => {}
    }
}

fn inspect_format(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let low = val.trim().to_ascii_lowercase();
    match low.as_str() {
        "chromaprint" => push("chromaprintrs", flag, val, "audio fingerprint muxer"),
        "mxf" | "mxf_d10" | "mxf_opatom" => push("mxfrs", flag, val, "MXF container"),
        "mp3" => push("lamers", flag, val, "MP3 output format"),
        "bluray" | "dvd" => push("opticalrs", flag, val, "optical disc format"),
        _ => {}
    }
}

fn inspect_url(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let low = val.trim().to_ascii_lowercase();
    if low.starts_with("srt://") {
        push("srtrs", flag, val, "SRT live transport protocol");
    } else if low.starts_with("rist://") {
        push("ristrs", flag, val, "RIST broadcast transport protocol");
    } else if low.starts_with("bluray:") || low.starts_with("dvd:") || low.ends_with(".iso") {
        push("opticalrs", flag, val, "optical disc I/O");
    } else if low.ends_with(".mxf") {
        push("mxfrs", flag, val, "MXF container input/output");
    } else if low.ends_with(".ass") || low.ends_with(".ssa") {
        push("subrs", flag, val, "ASS/SSA subtitle file");
    } else if low.ends_with(".sofa") {
        push("mysofars", flag, val, "SOFA HRTF dataset");
    }
}
