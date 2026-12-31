//! Static Ship of Theseus plank registry covering all 45 shipped NVM Rust
//! components targeting FFmpeg C libraries and runtime infrastructure.

/// Functional category of a plank within the FFmpeg architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Codec,
    Filter,
    Subtitle,
    Container,
    Transport,
    Audio,
    Color,
    Infra,
}

impl Category {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Codec => "Codec",
            Self::Filter => "Filter",
            Self::Subtitle => "Subtitle",
            Self::Container => "Container",
            Self::Transport => "Transport",
            Self::Audio => "Audio",
            Self::Color => "Color",
            Self::Infra => "Infra",
        }
    }
}

/// How a plank replaces its C counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplacementKind {
    /// Exports a matching system SONAME and intercepts FFmpeg via `LD_PRELOAD`.
    DropIn,
    /// Pure-Rust native engine / C-ABI library targeting a built-in FFmpeg module.
    NativeRust,
}

impl ReplacementKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DropIn => "DropIn",
            Self::NativeRust => "NativeRust",
        }
    }
}

/// Metadata for a single Ship of Theseus plank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plank {
    pub id: &'static str,
    pub repo_dir: &'static str,
    pub capi_pkg: &'static str,
    pub soname: &'static str,
    pub ffmpeg_surface: &'static str,
    pub c_deps_eliminated: &'static [&'static str],
    pub category: Category,
    pub replacement_kind: ReplacementKind,
    pub map_node: &'static str,
}

impl Plank {
    /// Returns true if this plank has a loadable shared library SONAME.
    pub const fn has_soname(&self) -> bool {
        !self.soname.is_empty() && !eq_bytes(self.soname.as_bytes(), b"none")
    }

    /// Returns the expected shared object basename for fallback lookup in `target/release`.
    pub fn capi_so_stem(&self) -> String {
        format!("lib{}.so", self.capi_pkg.replace('-', "_"))
    }
}

const fn eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Total number of shipped NVM Rust planks in the registry.
pub const PLANK_COUNT: usize = 45;

/// Complete static catalog of all 45 shipped NVM Rust planks.
pub const ALL_PLANKS: [Plank; PLANK_COUNT] = [
    Plank {
        id: "subrs",
        repo_dir: "subass-rs",
        capi_pkg: "subrs-capi",
        soname: "libass.so.9",
        ffmpeg_surface: "vf_ass / vf_subtitles",
        c_deps_eliminated: &["FreeType", "HarfBuzz", "FriBidi", "Fontconfig"],
        category: Category::Subtitle,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "sub-ass",
    },
    Plank {
        id: "vmafrs",
        repo_dir: "vmafrs",
        capi_pkg: "vmafrs-capi",
        soname: "libvmaf.so.3",
        ffmpeg_surface: "vf_libvmaf",
        c_deps_eliminated: &["libstdc++.so.6", "libvmaf"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-vmaf",
    },
    Plank {
        id: "soxrrs",
        repo_dir: "soxrrs",
        capi_pkg: "soxrrs-capi",
        soname: "libsoxr.so.0",
        ffmpeg_surface: "libswresample (soxr)",
        c_deps_eliminated: &["libgomp.so.1", "libsoxr"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "swr-soxr",
    },
    Plank {
        id: "zimgrs",
        repo_dir: "zimgrs",
        capi_pkg: "zimgrs-capi",
        soname: "libzimg.so.2",
        ffmpeg_surface: "vf_zscale",
        c_deps_eliminated: &["libstdc++.so.6", "libzimg"],
        category: Category::Color,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-zscale",
    },
    Plank {
        id: "vidstabrs",
        repo_dir: "vidstabrs",
        capi_pkg: "vidstabrs-capi",
        soname: "libvidstab.so.1.1",
        ffmpeg_surface: "vf_vidstabdetect / vf_vidstabtransform",
        c_deps_eliminated: &["libgomp.so.1", "libvidstab"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-vidstab",
    },
    Plank {
        id: "rubberbandrs",
        repo_dir: "rubberbandrs",
        capi_pkg: "rubberbandrs-capi",
        soname: "librubberband.so.2",
        ffmpeg_surface: "af_rubberband",
        c_deps_eliminated: &["libfftw3", "libsamplerate", "libstdc++.so.6"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-rubberband",
    },
    Plank {
        id: "chromaprintrs",
        repo_dir: "chromaprintrs",
        capi_pkg: "chromaprintrs-capi",
        soname: "libchromaprint.so.1",
        ffmpeg_surface: "-f chromaprint",
        c_deps_eliminated: &["libstdc++.so.6", "libchromaprint"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "fmt-chromaprint",
    },
    Plank {
        id: "mysofars",
        repo_dir: "mysofars",
        capi_pkg: "mysofars-capi",
        soname: "libmysofa.so.1",
        ffmpeg_surface: "af_sofalizer",
        c_deps_eliminated: &["libz.so.1", "C HDF5 parser"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-sofalizer",
    },
    Plank {
        id: "rnnoisers",
        repo_dir: "rnnoisers",
        capi_pkg: "rnnoisers-capi",
        soname: "libbs2b.so.0",
        ffmpeg_surface: "af_bs2b / af_arnndn",
        c_deps_eliminated: &["libbs2b", "libstdc++.so.6"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-audio-restore",
    },
    Plank {
        id: "lamers",
        repo_dir: "lamers",
        capi_pkg: "lamers-capi",
        soname: "libmp3lame.so.0",
        ffmpeg_surface: "libmp3lame (-c:a libmp3lame)",
        c_deps_eliminated: &["libmp3lame"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "aenc-mp3",
    },
    Plank {
        id: "bitmapsbrs",
        repo_dir: "bitmapsbrs",
        capi_pkg: "bitmapsbrs-capi",
        soname: "libbitmapsub.so.0",
        ffmpeg_surface: "pgssubdec / dvbsubdec / dvdsubdec",
        c_deps_eliminated: &["libavcodec bitmap sub C decoders"],
        category: Category::Subtitle,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "sub-bitmap",
    },
    Plank {
        id: "aribrs",
        repo_dir: "aribrs",
        capi_pkg: "aribrs-capi",
        soname: "libzvbi.so.0",
        ffmpeg_surface: "libzvbi-teletextdec / libaribb24",
        c_deps_eliminated: &["libzvbi", "libaribb24"],
        category: Category::Subtitle,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "sub-teletext-arib",
    },
    Plank {
        id: "srtrs",
        repo_dir: "srtrs",
        capi_pkg: "srtrs-capi",
        soname: "libsrt.so.1.5",
        ffmpeg_surface: "libsrt (srt://)",
        c_deps_eliminated: &["OpenSSL/GnuTLS", "libstdc++.so.6", "libsrt"],
        category: Category::Transport,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "proto-srt",
    },
    Plank {
        id: "ristrs",
        repo_dir: "ristrs",
        capi_pkg: "ristrs-capi",
        soname: "librist.so.4",
        ffmpeg_surface: "librist (rist://)",
        c_deps_eliminated: &["mbedtls", "librist"],
        category: Category::Transport,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "proto-rist",
    },
    Plank {
        id: "deintrs",
        repo_dir: "deintrs",
        capi_pkg: "deintrs-capi",
        soname: "libdeintrs.so.0",
        ffmpeg_surface: "vf_yadif / vf_bwdif / vf_estdif",
        c_deps_eliminated: &["libavfilter deinterlace C filters"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-deint",
    },
    Plank {
        id: "denoisers",
        repo_dir: "denoisers",
        capi_pkg: "denoisers-capi",
        soname: "libdenoisers.so.0",
        ffmpeg_surface: "vf_hqdn3d / vf_nlmeans / vf_bm3d",
        c_deps_eliminated: &["libavfilter denoise C filters"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-denoise",
    },
    Plank {
        id: "optflowrs",
        repo_dir: "optflowrs",
        capi_pkg: "optflowrs-capi",
        soname: "liboptflowrs.so.0",
        ffmpeg_surface: "vf_minterpolate / motion_estimation",
        c_deps_eliminated: &["libavfilter minterpolate C"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-optflow",
    },
    Plank {
        id: "mezzaniners",
        repo_dir: "mezzaniners",
        capi_pkg: "mezzaniners-capi",
        soname: "libmezzanine.so.0",
        ffmpeg_surface: "ffv1enc / proresenc / utvideoenc",
        c_deps_eliminated: &["libavcodec mezzanine C encoders"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "venc-mezzanine",
    },
    Plank {
        id: "mezzdecrs",
        repo_dir: "mezzdecrs",
        capi_pkg: "mezzdecrs-capi",
        soname: "libmezzdec.so.0",
        ffmpeg_surface: "proresdec2 / dnxhddec / ffv1dec",
        c_deps_eliminated: &["libavcodec mezzanine C decoders"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "vdec-mezzanine",
    },
    Plank {
        id: "placebors",
        repo_dir: "placebors",
        capi_pkg: "placebors-capi",
        soname: "libplacebo.so.338",
        ffmpeg_surface: "vf_libplacebo",
        c_deps_eliminated: &["libvulkan", "liblcms2", "libstdc++.so.6"],
        category: Category::Color,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "flt-placebo",
    },
    Plank {
        id: "filterdagrs",
        repo_dir: "filterdagrs",
        capi_pkg: "filterdagrs-capi",
        soname: "libfilterdag.so.0",
        ffmpeg_surface: "avfiltergraph / framesync",
        c_deps_eliminated: &["libavfilter graph engine C"],
        category: Category::Filter,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-dag",
    },
    Plank {
        id: "mxfrs",
        repo_dir: "mxfrs",
        capi_pkg: "mxfrs-capi",
        soname: "libmxfrs.so.0",
        ffmpeg_surface: "mxfdec / mxfenc (-f mxf)",
        c_deps_eliminated: &["libavformat MXF C mux/demux"],
        category: Category::Container,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "fmt-mxf",
    },
    Plank {
        id: "surroundrs",
        repo_dir: "surroundrs",
        capi_pkg: "surroundrs-capi",
        soname: "libsurroundrs.so.0",
        ffmpeg_surface: "ac3dec / dcadec / mlpdec",
        c_deps_eliminated: &["libavcodec surround C decoders"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "adec-surround",
    },
    Plank {
        id: "aacrs",
        repo_dir: "aacrs",
        capi_pkg: "aacrs-capi",
        soname: "libaacrs.so.0",
        ffmpeg_surface: "aacenc / libfdk-aac (-c:a aac)",
        c_deps_eliminated: &["libfdk-aac", "libavcodec aacenc C"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "aenc-aac",
    },
    Plank {
        id: "pixfmtrs",
        repo_dir: "pixfmtrs",
        capi_pkg: "pixfmtrs-capi",
        soname: "libpixfmtrs.so.0",
        ffmpeg_surface: "libswscale input/output exotic",
        c_deps_eliminated: &["libswscale C converters"],
        category: Category::Color,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "sws-exotic",
    },
    Plank {
        id: "speechrs",
        repo_dir: "speechrs",
        capi_pkg: "speechrs-capi",
        soname: "libspeechrs.so.0",
        ffmpeg_surface: "libspeex / opencore-amr / codec2",
        c_deps_eliminated: &["libspeex", "libopencore-amr", "libcodec2"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "adec-speech",
    },
    Plank {
        id: "vorbisac3rs",
        repo_dir: "vorbisac3rs",
        capi_pkg: "vorbisac3rs-capi",
        soname: "libvorbisac3rs.so.0",
        ffmpeg_surface: "libvorbisenc / ac3enc",
        c_deps_eliminated: &["libvorbisenc", "libavcodec ac3enc C"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "aenc-vorbis-ac3",
    },
    Plank {
        id: "opticalrs",
        repo_dir: "opticalrs",
        capi_pkg: "opticalrs-capi",
        soname: "libbluray.so.2",
        ffmpeg_surface: "libbluray / libdvdnav (bluray://)",
        c_deps_eliminated: &["libbluray", "libdvdnav", "libdvdread", "libxml2"],
        category: Category::Container,
        replacement_kind: ReplacementKind::DropIn,
        map_node: "io-optical",
    },
    Plank {
        id: "hwaccelrs",
        repo_dir: "hwaccelrs",
        capi_pkg: "hwaccelrs-capi",
        soname: "libhwaccelrs.so.0",
        ffmpeg_surface: "hwcontext_* / nvenc",
        c_deps_eliminated: &["libavutil hwcontext C glue"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "hw-accel",
    },
    Plank {
        id: "rustren",
        repo_dir: "rustren",
        capi_pkg: "clipen-render",
        soname: "none",
        ffmpeg_surface: "declarative video renderer",
        c_deps_eliminated: &["legacy C/JS compositor"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "gfx-render",
    },
    Plank {
        id: "cef-rs",
        repo_dir: "cef-rs",
        capi_pkg: "cef-rs-worker",
        soname: "libcef.so",
        ffmpeg_surface: "HTML/CSS web layer sidecar",
        c_deps_eliminated: &["in-process browser C glue"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "gfx-web",
    },
    Plank {
        id: "probers",
        repo_dir: "probers",
        capi_pkg: "probers-capi",
        soname: "libprobers.so.0",
        ffmpeg_surface: "ffprobe media & bitstream inspector",
        c_deps_eliminated: &["libavformat probe C stack"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "cli-ffprobe",
    },
    Plank {
        id: "mpegtsrs",
        repo_dir: "mpegtsrs",
        capi_pkg: "mpegtsrs-capi",
        soname: "libmpegtsrs.so.0",
        ffmpeg_surface: "mpegts / mpegtsenc (-f mpegts)",
        c_deps_eliminated: &["libavformat MPEG-TS C mux/demux"],
        category: Category::Container,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "fmt-ts",
    },
    Plank {
        id: "cears",
        repo_dir: "cears",
        capi_pkg: "cears-capi",
        soname: "libcears.so.0",
        ffmpeg_surface: "ccaption_dec / CEA-608 / CEA-708",
        c_deps_eliminated: &["libavcodec closed-caption C decoder"],
        category: Category::Subtitle,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "sub-cea",
    },
    Plank {
        id: "bsfrs",
        repo_dir: "bsfrs",
        capi_pkg: "bsfrs-capi",
        soname: "libbsfrs.so.0",
        ffmpeg_surface: "h264/hevc_mp4toannexb, aac_adtstoasc, filter_units",
        c_deps_eliminated: &["libavcodec BSF C stack"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "hw-bsf",
    },
    Plank {
        id: "lut3drs",
        repo_dir: "lut3drs",
        capi_pkg: "lut3drs-capi",
        soname: "liblut3drs.so.0",
        ffmpeg_surface: "vf_lut3d / haldclut",
        c_deps_eliminated: &["libavfilter lut3d C filter"],
        category: Category::Color,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-lut3d",
    },
    Plank {
        id: "eqfftrs",
        repo_dir: "eqfftrs",
        capi_pkg: "eqfftrs-capi",
        soname: "libeqfftrs.so.0",
        ffmpeg_surface: "af_biquads / af_acompressor / af_afftdn",
        c_deps_eliminated: &["libavfilter audio EQ/FFT C filters"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "flt-eq-fft",
    },
    Plank {
        id: "rematrixrs",
        repo_dir: "rematrixrs",
        capi_pkg: "rematrixrs-capi",
        soname: "librematrixrs.so.0",
        ffmpeg_surface: "libswresample rematrix / dither",
        c_deps_eliminated: &["libswresample C rematrix & dither"],
        category: Category::Audio,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "swr-matrix",
    },
    Plank {
        id: "framers",
        repo_dir: "framers",
        capi_pkg: "framers-capi",
        soname: "libframers.so.0",
        ffmpeg_surface: "AVFrame / BufferPool / HDR side data",
        c_deps_eliminated: &["libavutil frame & pool C core"],
        category: Category::Infra,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "util-frame",
    },
    Plank {
        id: "hlsdashrs",
        repo_dir: "hlsdashrs",
        capi_pkg: "hlsdashrs-capi",
        soname: "libhlsdashrs.so.0",
        ffmpeg_surface: "hls / hlsenc / dashenc",
        c_deps_eliminated: &["libavformat HLS/DASH C packager"],
        category: Category::Transport,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "proto-hls-dash",
    },
    Plank {
        id: "mkvrs",
        repo_dir: "mkvrs",
        capi_pkg: "mkvrs-capi",
        soname: "libmkvrs.so.0",
        ffmpeg_surface: "matroskadec / matroskaenc (-f matroska/webm)",
        c_deps_eliminated: &["libavformat Matroska/WebM C mux/demux"],
        category: Category::Container,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "fmt-mkv",
    },
    Plank {
        id: "legacyfmtrs",
        repo_dir: "legacyfmtrs",
        capi_pkg: "legacyfmtrs-capi",
        soname: "liblegacyfmtrs.so.0",
        ffmpeg_surface: "flv / avi / asf / nut",
        c_deps_eliminated: &["libavformat legacy C containers"],
        category: Category::Container,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "fmt-legacy",
    },
    Plank {
        id: "rtmprs",
        repo_dir: "rtmprs",
        capi_pkg: "rtmprs-capi",
        soname: "librtmprs.so.0",
        ffmpeg_surface: "rtmp / rtsp / sdp / rtp",
        c_deps_eliminated: &["libavformat RTMP/RTSP/RTP C stack"],
        category: Category::Transport,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "proto-rtmp-rtsp",
    },
    Plank {
        id: "opusrs",
        repo_dir: "opusrs",
        capi_pkg: "opusrs-capi",
        soname: "libopusrs.so.0",
        ffmpeg_surface: "libopus CELT-only (-c:a libopus)",
        c_deps_eliminated: &["libopus C CELT encoder path"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "aenc-opus",
    },
    Plank {
        id: "vp9rs",
        repo_dir: "vp9rs",
        capi_pkg: "vp9rs-capi",
        soname: "libvp9rs.so.0",
        ffmpeg_surface: "libvpx-vp9 VP9 Profile 0 + WebM/Alpha (-c:v libvpx-vp9)",
        c_deps_eliminated: &["libvpx C VP9 encoder path"],
        category: Category::Codec,
        replacement_kind: ReplacementKind::NativeRust,
        map_node: "venc-vp9",
    },
];

/// Look up a plank by its `id`, `repo_dir`, `soname`, or `map_node`.
pub fn find_plank(query: &str) -> Option<&'static Plank> {
    let q = query.trim();
    ALL_PLANKS.iter().find(|p| {
        p.id.eq_ignore_ascii_case(q)
            || p.repo_dir.eq_ignore_ascii_case(q)
            || p.soname.eq_ignore_ascii_case(q)
            || p.map_node.eq_ignore_ascii_case(q)
    })
}

/// Zero-allocation ASCII case-insensitive substring check.
#[inline]
pub(crate) fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Zero-allocation ASCII case-insensitive prefix check.
#[inline]
pub(crate) fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    let h = haystack.as_bytes();
    let p = prefix.as_bytes();
    h.len() >= p.len() && h[..p.len()].eq_ignore_ascii_case(p)
}

/// Zero-allocation ASCII case-insensitive suffix check.
#[inline]
pub(crate) fn ends_with_ascii_ci(haystack: &str, suffix: &str) -> bool {
    let h = haystack.as_bytes();
    let s = suffix.as_bytes();
    h.len() >= s.len() && h[h.len() - s.len()..].eq_ignore_ascii_case(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn registry_has_unique_ids_and_matches_count() {
        assert_eq!(ALL_PLANKS.len(), PLANK_COUNT);
        let mut seen = BTreeSet::new();
        for p in ALL_PLANKS {
            assert!(!p.id.is_empty());
            assert!(!p.soname.is_empty());
            assert!(seen.insert(p.id), "duplicate plank id: {}", p.id);
        }
    }
}
