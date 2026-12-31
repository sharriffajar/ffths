//! Dry-run FFmpeg command parser and plank interceptor.
//!
//! Parses `-vf`, `-af`, `-lavfi`, `-filter_complex`, `-c:a`, `-acodec`,
//! `-c:v`, `-vcodec`, `-c:s`, `-scodec`, `-f`, `-hwaccel`, and URL protocols
//! (`srt://`, `rist://`, `bluray:`) without panicking on arbitrary or malformed
//! inputs. Uses quote-aware splitting and zero-allocation ASCII matching to
//! avoid false positives and maximize throughput.

use crate::planks::{
    contains_ascii_ci, ends_with_ascii_ci, starts_with_ascii_ci, Plank, ALL_PLANKS,
};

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
    let mut matches: Vec<AuditMatch> = Vec::with_capacity(8);
    let mut unique_planks: Vec<&'static Plank> = Vec::with_capacity(8);
    let mut seen_mask = 0u64;

    let mut push_match = |plank_id: &str, flag: &str, token: &str, reason: &str| {
        if let Some((idx, plank)) = find_plank_indexed(plank_id) {
            let dup = matches
                .iter()
                .any(|m| m.plank.id == plank.id && m.token.eq_ignore_ascii_case(token));
            if !dup {
                matches.push(AuditMatch {
                    plank,
                    flag: flag.to_string(),
                    token: token.to_string(),
                    reason: reason.to_string(),
                });
            }
            if idx < 64 && (seen_mask & (1u64 << idx)) == 0 {
                seen_mask |= 1u64 << idx;
                unique_planks.push(plank);
            }
        }
    };

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if is_filter_flag(arg) {
            if let Some(val) = args.get(i + 1) {
                inspect_filtergraph(arg, val, &mut push_match);
                i += 1;
            }
        } else if is_audio_codec_flag(arg) {
            if let Some(val) = args.get(i + 1) {
                inspect_audio_codec(arg, val, &mut push_match);
                i += 1;
            }
        } else if is_video_codec_flag(arg) {
            if let Some(val) = args.get(i + 1) {
                inspect_video_codec(arg, val, &mut push_match);
                i += 1;
            }
        } else if is_subtitle_codec_flag(arg) {
            if let Some(val) = args.get(i + 1) {
                inspect_subtitle_codec(arg, val, &mut push_match);
                i += 1;
            }
        } else if arg == "-f" {
            if let Some(val) = args.get(i + 1) {
                inspect_format(arg, val, &mut push_match);
                i += 1;
            }
        } else if arg == "-hwaccel" {
            if let Some(val) = args.get(i + 1) {
                push_match("hwaccelrs", arg, val, "hardware accel context");
                i += 1;
            }
        } else if arg == "-bsf" || arg.starts_with("-bsf:") {
            if let Some(val) = args.get(i + 1) {
                push_match("bsfrs", arg, val, "bitstream filter");
                i += 1;
            }
        } else if arg == "-i" {
            if let Some(val) = args.get(i + 1) {
                inspect_url(arg, val, &mut push_match);
                i += 1;
            }
        } else if is_metadata_or_opaque_value_flag(arg) {
            if args.get(i + 1).is_some() {
                i += 1;
            }
        } else if !arg.starts_with('-') {
            inspect_url("arg", arg, &mut push_match);
        }
        i += 1;
    }

    AuditReport {
        args: args.to_vec(),
        matches,
        unique_planks,
    }
}

#[inline]
fn find_plank_indexed(id: &str) -> Option<(usize, &'static Plank)> {
    ALL_PLANKS
        .iter()
        .enumerate()
        .find(|(_, p)| p.id.eq_ignore_ascii_case(id))
}

#[inline]
fn is_metadata_or_opaque_value_flag(arg: &str) -> bool {
    matches!(
        arg,
        "-metadata"
            | "-title"
            | "-comment"
            | "-author"
            | "-copyright"
            | "-map_metadata"
            | "-map"
            | "-pix_fmt"
    ) || arg.starts_with("-metadata:")
        || arg.starts_with("-tag:")
        || arg.starts_with("-pix_fmt:")
}

#[inline]
fn is_filter_flag(arg: &str) -> bool {
    matches!(arg, "-vf" | "-af" | "-lavfi" | "-filter_complex")
        || arg.starts_with("-filter:v")
        || arg.starts_with("-filter:a")
}

#[inline]
fn is_audio_codec_flag(arg: &str) -> bool {
    matches!(arg, "-acodec" | "-c:a" | "-codec:a")
        || arg.starts_with("-c:a:")
        || arg.starts_with("-codec:a:")
}

#[inline]
fn is_video_codec_flag(arg: &str) -> bool {
    matches!(arg, "-vcodec" | "-c:v" | "-codec:v")
        || arg.starts_with("-c:v:")
        || arg.starts_with("-codec:v:")
}

#[inline]
fn is_subtitle_codec_flag(arg: &str) -> bool {
    matches!(arg, "-scodec" | "-c:s" | "-codec:s")
        || arg.starts_with("-c:s:")
        || arg.starts_with("-codec:s:")
}

/// Split `s` on unquoted occurrences of `sep` (respecting `'...'`, `"..."`, and
/// backslash escapes), calling `f` for each segment.
fn for_each_quoted_sep(s: &str, sep: impl Fn(u8) -> bool, mut f: impl FnMut(&str)) -> usize {
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut count = 0usize;

    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' && !in_single {
            escaped = true;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if !in_single && !in_double && sep(b) {
            f(&s[start..i]);
            count += 1;
            start = i + 1;
        }
    }
    if start <= s.len() {
        f(&s[start..]);
        count += 1;
    }
    count
}

/// Split a filtergraph on unquoted `,` and `;` separators (respecting `'...'`,
/// `"..."`, and backslash escapes), calling `f` for each segment.
fn for_each_filter_segment(graph: &str, f: impl FnMut(&str)) -> usize {
    for_each_quoted_sep(graph, |b| b == b',' || b == b';', f)
}

fn has_unquoted_semicolon(graph: &str) -> bool {
    let bytes = graph.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for &b in bytes {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' && !in_single {
            escaped = true;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if !in_single && !in_double && b == b';' {
            return true;
        }
    }
    false
}

fn inspect_filtergraph(flag: &str, graph: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let mut active_stages = 0usize;
    let has_semicolon = has_unquoted_semicolon(graph);

    for_each_filter_segment(graph, |segment| {
        let mut s = segment.trim();
        while s.starts_with('[') {
            match s.find(']') {
                Some(pos) => s = s[pos + 1..].trim(),
                None => break,
            }
        }
        let (name_raw, opts_raw) = match s.split_once('=') {
            Some((n, o)) => {
                let o_clean = match o.rfind('[') {
                    Some(pos) if o.ends_with(']') => o[..pos].trim(),
                    _ => o.trim(),
                };
                (n.trim(), o_clean)
            }
            None => {
                // Strip trailing output pad label such as `rubberband[a]`.
                let trimmed = match s.find('[') {
                    Some(pos) => s[..pos].trim(),
                    None => s,
                };
                (trimmed, "")
            }
        };
        if name_raw.is_empty() {
            return;
        }
        active_stages += 1;

        // Exact ASCII case-insensitive filter name matching prevents traps like
        // `pass` or `class` falsely triggering `ass`.
        if name_raw.eq_ignore_ascii_case("ass") || name_raw.eq_ignore_ascii_case("subtitles") {
            push("subrs", flag, name_raw, "ASS/SSA subtitle filter");
        } else if name_raw.eq_ignore_ascii_case("libvmaf") {
            push("vmafrs", flag, name_raw, "VMAF quality filter");
        } else if name_raw.eq_ignore_ascii_case("zscale") {
            push("zimgrs", flag, name_raw, "HDR colorspace/scale filter");
        } else if name_raw.eq_ignore_ascii_case("vidstabdetect")
            || name_raw.eq_ignore_ascii_case("vidstabtransform")
        {
            push("vidstabrs", flag, name_raw, "2-pass video stabilization");
        } else if name_raw.eq_ignore_ascii_case("rubberband") {
            push("rubberbandrs", flag, name_raw, "time-stretch / pitch-shift");
        } else if name_raw.eq_ignore_ascii_case("sofalizer") {
            push("mysofars", flag, name_raw, "HRTF / SOFA spatial audio");
        } else if name_raw.eq_ignore_ascii_case("bs2b") || name_raw.eq_ignore_ascii_case("arnndn") {
            push("rnnoisers", flag, name_raw, "audio restoration / bs2b");
        } else if name_raw.eq_ignore_ascii_case("libplacebo") {
            push("placebors", flag, name_raw, "HDR tone/gamut mapping");
        } else if name_raw.eq_ignore_ascii_case("yadif")
            || name_raw.eq_ignore_ascii_case("bwdif")
            || name_raw.eq_ignore_ascii_case("estdif")
        {
            push("deintrs", flag, name_raw, "video deinterlacer");
        } else if name_raw.eq_ignore_ascii_case("hqdn3d")
            || name_raw.eq_ignore_ascii_case("nlmeans")
            || name_raw.eq_ignore_ascii_case("bm3d")
        {
            push(
                "denoisers",
                flag,
                name_raw,
                "spatial/temporal video denoiser",
            );
        } else if name_raw.eq_ignore_ascii_case("minterpolate") {
            push("optflowrs", flag, name_raw, "optical flow interpolation");
        } else if name_raw.eq_ignore_ascii_case("lut3d") {
            push("lut3drs", flag, name_raw, "3D LUT color grading");
        } else if name_raw.eq_ignore_ascii_case("biquad")
            || name_raw.eq_ignore_ascii_case("acompressor")
            || name_raw.eq_ignore_ascii_case("afftdn")
        {
            push("eqfftrs", flag, name_raw, "audio EQ/dynamics/FFT filter");
        } else if name_raw.eq_ignore_ascii_case("pan")
            || name_raw.eq_ignore_ascii_case("channelmap")
        {
            push("rematrixrs", flag, name_raw, "audio channel matrix/remap");
        } else if name_raw.eq_ignore_ascii_case("readeia608")
            || name_raw.eq_ignore_ascii_case("cea608")
            || name_raw.eq_ignore_ascii_case("cea708")
        {
            push("cears", flag, name_raw, "CEA-608/708 closed captions");
        } else if name_raw.eq_ignore_ascii_case("showinfo") {
            push("framers", flag, name_raw, "frame metadata inspection");
        } else if name_raw.eq_ignore_ascii_case("aresample") {
            // Match actual `resampler=soxr` option with quote-aware ':' splitting.
            let mut uses_soxr = false;
            for_each_quoted_sep(
                opts_raw,
                |b| b == b':',
                |kv| {
                    if let Some((k, v)) = kv.split_once('=') {
                        let v = v.trim().trim_matches('\'').trim_matches('"');
                        if k.trim().eq_ignore_ascii_case("resampler")
                            && v.eq_ignore_ascii_case("soxr")
                        {
                            uses_soxr = true;
                        }
                    }
                },
            );
            if uses_soxr {
                push(
                    "soxrrs",
                    flag,
                    "aresample=soxr",
                    "SoX high-quality resampler",
                );
            }
        } else if (name_raw.eq_ignore_ascii_case("scale")
            || name_raw.eq_ignore_ascii_case("format"))
            && (contains_ascii_ci(opts_raw, "p010")
                || contains_ascii_ci(opts_raw, "p016")
                || contains_ascii_ci(opts_raw, "v210")
                || contains_ascii_ci(opts_raw, "ayuv")
                || contains_ascii_ci(opts_raw, "rgb48"))
        {
            push("pixfmtrs", flag, name_raw, "exotic pixel format conversion");
        }
    });

    if (has_semicolon && active_stages >= 2) || active_stages >= 3 {
        push("filterdagrs", flag, "graph", "multi-stage filter DAG");
    }
}

fn inspect_audio_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let v = val.trim();
    if v.eq_ignore_ascii_case("libmp3lame") || v.eq_ignore_ascii_case("mp3") {
        push("lamers", flag, val, "MP3 encoder");
    } else if v.eq_ignore_ascii_case("aac") || v.eq_ignore_ascii_case("libfdk_aac") {
        push("aacrs", flag, val, "AAC encoder");
    } else if v.eq_ignore_ascii_case("ac3")
        || v.eq_ignore_ascii_case("eac3")
        || v.eq_ignore_ascii_case("dca")
        || v.eq_ignore_ascii_case("dts")
        || v.eq_ignore_ascii_case("mlp")
        || v.eq_ignore_ascii_case("truehd")
    {
        push("surroundrs", flag, val, "surround audio codec");
        if v.eq_ignore_ascii_case("ac3") {
            push("vorbisac3rs", flag, val, "AC-3 audio encoder");
        }
    } else if v.eq_ignore_ascii_case("libvorbis") || v.eq_ignore_ascii_case("vorbis") {
        push("vorbisac3rs", flag, val, "Vorbis audio encoder");
    } else if v.eq_ignore_ascii_case("libopus") || v.eq_ignore_ascii_case("opus") {
        push("opusrs", flag, val, "Opus audio codec");
    } else if v.eq_ignore_ascii_case("libspeex")
        || v.eq_ignore_ascii_case("speex")
        || v.eq_ignore_ascii_case("libopencore_amrnb")
        || v.eq_ignore_ascii_case("libopencore_amrwb")
        || v.eq_ignore_ascii_case("amr_nb")
        || v.eq_ignore_ascii_case("amr_wb")
        || v.eq_ignore_ascii_case("libcodec2")
        || v.eq_ignore_ascii_case("codec2")
    {
        push("speechrs", flag, val, "speech codec");
    }
}

fn inspect_video_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let v = val.trim();
    if v.eq_ignore_ascii_case("ffv1")
        || v.eq_ignore_ascii_case("prores")
        || v.eq_ignore_ascii_case("prores_ks")
        || v.eq_ignore_ascii_case("prores_aw")
        || v.eq_ignore_ascii_case("utvideo")
    {
        push("mezzaniners", flag, val, "mezzanine video encoder");
        push("mezzdecrs", flag, val, "mezzanine video decoder");
    } else if v.eq_ignore_ascii_case("dnxhd") || v.eq_ignore_ascii_case("dnxhr") {
        push("mezzdecrs", flag, val, "DNxHD/DNxHR mezzanine decoder");
    } else if v.eq_ignore_ascii_case("libvpx-vp9") || v.eq_ignore_ascii_case("vp9") {
        push("vp9rs", flag, val, "VP9 Profile 0 video encoder");
    } else if contains_ascii_ci(v, "nvenc")
        || contains_ascii_ci(v, "vaapi")
        || contains_ascii_ci(v, "qsv")
    {
        push("hwaccelrs", flag, val, "hardware video codec");
    }
}

fn inspect_subtitle_codec(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let v = val.trim();
    if v.eq_ignore_ascii_case("ass") || v.eq_ignore_ascii_case("ssa") {
        push("subrs", flag, val, "ASS/SSA subtitle codec");
    } else if v.eq_ignore_ascii_case("hdmv_pgs_subtitle")
        || v.eq_ignore_ascii_case("pgssub")
        || v.eq_ignore_ascii_case("dvb_subtitle")
        || v.eq_ignore_ascii_case("dvbsub")
        || v.eq_ignore_ascii_case("dvd_subtitle")
        || v.eq_ignore_ascii_case("dvdsub")
    {
        push("bitmapsbrs", flag, val, "bitmap subtitle decoder");
    } else if v.eq_ignore_ascii_case("dvb_teletext")
        || v.eq_ignore_ascii_case("libzvbi_teletextdec")
        || v.eq_ignore_ascii_case("arib_caption")
        || v.eq_ignore_ascii_case("libaribb24")
    {
        push("aribrs", flag, val, "Teletext / ARIB broadcast caption");
    }
}

fn inspect_format(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let v = val.trim();
    if v.eq_ignore_ascii_case("chromaprint") {
        push("chromaprintrs", flag, val, "audio fingerprint muxer");
    } else if v.eq_ignore_ascii_case("mxf")
        || v.eq_ignore_ascii_case("mxf_d10")
        || v.eq_ignore_ascii_case("mxf_opatom")
    {
        push("mxfrs", flag, val, "MXF container");
    } else if v.eq_ignore_ascii_case("mp3") {
        push("lamers", flag, val, "MP3 output format");
    } else if v.eq_ignore_ascii_case("bluray") || v.eq_ignore_ascii_case("dvd") {
        push("opticalrs", flag, val, "optical disc format");
    } else if v.eq_ignore_ascii_case("matroska") || v.eq_ignore_ascii_case("webm") {
        push("mkvrs", flag, val, "Matroska / WebM container");
    } else if v.eq_ignore_ascii_case("mpegts") {
        push("mpegtsrs", flag, val, "MPEG-TS container");
    } else if v.eq_ignore_ascii_case("hls") || v.eq_ignore_ascii_case("dash") {
        push("hlsdashrs", flag, val, "HLS / DASH adaptive manifest");
    } else if v.eq_ignore_ascii_case("flv")
        || v.eq_ignore_ascii_case("avi")
        || v.eq_ignore_ascii_case("asf")
        || v.eq_ignore_ascii_case("rm")
    {
        push("legacyfmtrs", flag, val, "legacy container format");
    } else if v.eq_ignore_ascii_case("rawvideo") {
        push("framers", flag, val, "raw video frame stream");
    }
}

fn inspect_url(flag: &str, val: &str, push: &mut impl FnMut(&str, &str, &str, &str)) {
    let v = val.trim();
    if starts_with_ascii_ci(v, "srt://") {
        push("srtrs", flag, val, "SRT live transport protocol");
    } else if starts_with_ascii_ci(v, "rist://") {
        push("ristrs", flag, val, "RIST broadcast transport protocol");
    } else if starts_with_ascii_ci(v, "rtmp://") || starts_with_ascii_ci(v, "rtmps://") {
        push("rtmprs", flag, val, "RTMP live transport protocol");
    } else if ends_with_ascii_ci(v, ".mkv") || ends_with_ascii_ci(v, ".webm") {
        push("mkvrs", flag, val, "Matroska / WebM container input/output");
    } else if ends_with_ascii_ci(v, ".ts") || ends_with_ascii_ci(v, ".m2ts") {
        push("mpegtsrs", flag, val, "MPEG-TS container input/output");
    } else if starts_with_ascii_ci(v, "bluray:")
        || starts_with_ascii_ci(v, "dvd:")
        || ends_with_ascii_ci(v, ".iso")
    {
        push("opticalrs", flag, val, "optical disc I/O");
    } else if ends_with_ascii_ci(v, ".mxf") {
        push("mxfrs", flag, val, "MXF container input/output");
    } else if ends_with_ascii_ci(v, ".ass") || ends_with_ascii_ci(v, ".ssa") {
        push("subrs", flag, val, "ASS/SSA subtitle file");
    } else if ends_with_ascii_ci(v, ".sofa") {
        push("mysofars", flag, val, "SOFA HRTF dataset");
    } else if ends_with_ascii_ci(v, ".m3u8") || ends_with_ascii_ci(v, ".mpd") {
        push("hlsdashrs", flag, val, "HLS / DASH manifest");
    } else if ends_with_ascii_ci(v, ".flv")
        || ends_with_ascii_ci(v, ".avi")
        || ends_with_ascii_ci(v, ".wmv")
        || ends_with_ascii_ci(v, ".asf")
        || ends_with_ascii_ci(v, ".rm")
        || ends_with_ascii_ci(v, ".rmvb")
    {
        push("legacyfmtrs", flag, val, "legacy container input/output");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audits_vp9_opus_mkv_and_streaming_rules() {
        let args: Vec<String> = [
            "-i",
            "in.mkv",
            "-c:v",
            "libvpx-vp9",
            "-c:a",
            "libopus",
            "rtmp://live.example.com/app/key",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let report = audit_ffmpeg_args(&args);
        assert!(report.has_plank("vp9rs"));
        assert!(report.has_plank("opusrs"));
        assert!(report.has_plank("mkvrs"));
        assert!(report.has_plank("rtmprs"));
    }

    #[test]
    fn quote_aware_filtergraph_and_soxr() {
        let quoted_semi: Vec<String> = ["-vf", "drawtext=text='a;b',scale=1280:720"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert!(!audit_ffmpeg_args(&quoted_semi).has_plank("filterdagrs"));

        let quoted_soxr: Vec<String> = ["-af", "aresample=resampler='soxr'"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert!(audit_ffmpeg_args(&quoted_soxr).has_plank("soxrrs"));

        let quoted_colon_soxr: Vec<String> = [
            "-af",
            "aresample=out_chlayout='stereo:downmix':resampler='soxr'",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert!(audit_ffmpeg_args(&quoted_colon_soxr).has_plank("soxrrs"));

        let metadata_mkv: Vec<String> = ["-metadata", "title=foo.mkv"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert!(!audit_ffmpeg_args(&metadata_mkv).has_plank("mkvrs"));

        let eq_lut: Vec<String> = ["-vf", "lut3d=file=grade.cube", "-af", "afftdn"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let r = audit_ffmpeg_args(&eq_lut);
        assert!(r.has_plank("lut3drs"));
        assert!(r.has_plank("eqfftrs"));
    }

    #[test]
    fn audits_bsf_hls_legacy_rematrix_cea_and_frames() {
        let args: Vec<String> = [
            "-i",
            "in.flv",
            "-bsf:v",
            "h264_mp4toannexb",
            "-af",
            "pan=stereo|c0=FL|c1=FR",
            "-vf",
            "readeia608,showinfo",
            "-f",
            "hls",
            "out.m3u8",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let r = audit_ffmpeg_args(&args);
        assert!(r.has_plank("legacyfmtrs"));
        assert!(r.has_plank("bsfrs"));
        assert!(r.has_plank("rematrixrs"));
        assert!(r.has_plank("cears"));
        assert!(r.has_plank("framers"));
        assert!(r.has_plank("hlsdashrs"));
    }
}
