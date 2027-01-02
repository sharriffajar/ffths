#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use eqfftrs_core::biquad::{Biquad, BiquadTopology, FilterType};
#[cfg(feature = "h264")]
use h264encrs_core::{
    EncodeMode, Encoder as H264Encoder, EncoderConfig as H264EncoderConfig, Preset as H264Preset,
    Yuv420Frame as H264Yuv420Frame,
};
use mkvrs_core::{demux, DocType, Lacing, Muxer, MuxerConfig, Packet, Track, TrackType, VideoInfo};
use probers_core::{format_json, probe_file};
use rematrixrs_core::{mix_interleaved_f64, ChannelLayout, RematrixMatrix, RematrixParams};
use vp9rs_core::{
    build_show_existing_frame_packet, build_superframe, crf_to_q, encode_inter_frame,
    encode_inter_frame_lossy_cfg, encode_inter_frame_lossy_refs,
    encode_inter_frame_lossy_refs_hybrid, encode_inter_frame_lossy_refs_hybrid_state,
    encode_inter_frame_lossy_refs_state, encode_inter_frame_lossy_refs_show,
    encode_inter_frame_lossy_refs_show_state,
    encode_inter_frame_lossy_tiled, encode_inter_frame_lossy_tiled_chroma,
    encode_intra_keyframe, encode_intra_keyframe_lossy_cfg, encode_intra_keyframe_lossy_tiled,
    encode_intra_keyframe_lossy_tiled_chroma, mux_webm_vp9, rgba_to_yuva420, BitrateMode,
    LossyConfig, PrevFrameMiState, RateControlMode, RateController, WebmFrame,
    Yuv420Buf as Vp9Yuv420Buf,
    Yuv420Frame as Vp9Yuv420Frame,
};

const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

const WAV_FMT_PCM: u16 = 1;
const WAV_FMT_IEEE_FLOAT: u16 = 3;
const WAV_FMT_EXTENSIBLE: u16 = 0xFFFE;

// KSDATAFORMAT_SUBTYPE_PCM: 00000001-0000-0010-8000-00aa00389b71 (little-endian GUID bytes)
const GUID_SUBTYPE_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: 00000003-0000-0010-8000-00aa00389b71 (little-endian GUID bytes)
const GUID_SUBTYPE_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WavSampleFormat {
    Pcm16,
    Float32,
}

#[derive(Debug, Clone)]
struct WavAudio {
    sample_rate: u32,
    channels: usize,
    channel_mask: Option<u32>,
    format: WavSampleFormat,
    samples: Vec<f64>,
}

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "ffths-run error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    if args.is_empty() {
        return Err(usage());
    }
    match args[0].as_str() {
        "probe" => cmd_probe(&args[1..]),
        "remux-mkv" => cmd_remux_mkv(&args[1..]),
        "audio-dsp" => cmd_audio_dsp(&args[1..]),
        "encode-webm" => cmd_encode_webm(&args[1..]),
        "encode-webm-alpha" => cmd_encode_webm_alpha(&args[1..]),
        "encode-h264" => cmd_encode_h264(&args[1..]),
        "-h" | "--help" | "help" => {
            let mut out = io::stdout().lock();
            let _ = write!(out, "{}", usage());
            Ok(())
        }
        other => Err(format!("unknown subcommand '{other}'\n{}", usage())),
    }
}

fn usage() -> String {
    "Usage:\n  \
     ffths-run probe <input>\n  \
     ffths-run remux-mkv <input.mkv> <output.mkv>\n  \
     ffths-run audio-dsp <input.wav> <output.wav> [--downmix stereo|mono] [--lowpass HZ]\n  \
     ffths-run encode-webm <input.yuv> <output.webm> --width W --height H [--fps 30] [--qindex 0..255]\n  \
     \x20           [--crf 0..63 | --bitrate KBPS --rc-mode cbr|vbr] [--preset draft|fast|balanced|quality] [--tx-select] [--tx-32x32] [--intra-modes] [--multi-ref] [--altref-lag N] [--subpel] [--split-8x8] [--kf-boost N] [--adaptive-split|--no-adaptive-split] [--fast] [--no-lf] [-q|--quiet]  (note: --bitrate RC converges per GOP for parallelism)\n  \
     ffths-run encode-webm-alpha <input.rgba> <output.webm> --width W --height H [--fps 30] [--qindex 0..255]\n  \
     \x20                 [--crf 0..63 | --bitrate KBPS --rc-mode cbr|vbr] [--gop 60]  (per-GOP RC)\n  \
     ffths-run encode-h264 <input.yuv> <output.h264> --width W --height H [--fps 30] [--qp 28] [--lossless] [--intra] [--gop 60]  (opt-in: --features h264)\n"
        .to_owned()
}

fn cmd_probe(args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: ffths-run probe <input>".to_owned());
    }
    let report = probe_file(&args[0]).map_err(|e| format!("probe failed: {e}"))?;
    let json = format_json(&report);
    let mut out = io::stdout().lock();
    out.write_all(json.as_bytes())
        .map_err(|e| format!("stdout write failed: {e}"))?;
    Ok(())
}

/// Maximum file size loaded wholly into RAM by in-memory subcommands (2 GiB).
const MAX_INMEM_INPUT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn read_file_bounded(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file =
        fs::File::open(path).map_err(|e| format!("failed to open '{}': {e}", path.display()))?;
    let mut buf = Vec::new();
    let limit = MAX_INMEM_INPUT_BYTES.saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
    if (buf.len() as u64) > MAX_INMEM_INPUT_BYTES {
        return Err(format!(
            "input '{}' exceeds in-memory limit of {MAX_INMEM_INPUT_BYTES} bytes",
            path.display()
        ));
    }
    Ok(buf)
}

fn cmd_remux_mkv(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("usage: ffths-run remux-mkv <input.mkv> <output.mkv>".to_owned());
    }
    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let bytes = read_file_bounded(input_path)?;
    let parsed = demux(&bytes).map_err(|e| format!("mkv demux failed: {e:?}"))?;

    let doc_type = match parsed.header.doc_type {
        DocType::WebM => DocType::WebM,
        _ => DocType::Matroska,
    };
    let timecode_scale = if parsed.info.timecode_scale == 0 {
        1_000_000
    } else {
        parsed.info.timecode_scale
    };

    let mut muxer = Muxer::new(MuxerConfig {
        doc_type,
        timecode_scale,
        muxing_app: "ffths-run".to_owned(),
        writing_app: "ffths-run".to_owned(),
        title: parsed.info.title,
        write_cues: true,
        max_cluster_duration_ms: 5_000,
    });

    for track in parsed.tracks {
        muxer
            .add_track(track)
            .map_err(|e| format!("mkv add_track failed: {e:?}"))?;
    }
    for packet in parsed.packets {
        muxer
            .add_packet(packet)
            .map_err(|e| format!("mkv add_packet failed: {e:?}"))?;
    }

    let out_bytes = muxer
        .finish()
        .map_err(|e| format!("mkv mux finish failed: {e:?}"))?;
    fs::write(output_path, &out_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", output_path.display()))?;
    Ok(())
}

fn cmd_audio_dsp(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: ffths-run audio-dsp <input.wav> <output.wav> [--downmix stereo|mono] [--lowpass HZ]"
                .to_owned(),
        );
    }

    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let mut downmix: Option<ChannelLayout> = None;
    let mut lowpass_hz: Option<f64> = None;

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--downmix" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --downmix".to_owned())?;
                downmix = match val.as_str() {
                    "stereo" => Some(ChannelLayout::STEREO),
                    "mono" => Some(ChannelLayout::MONO),
                    other => {
                        return Err(format!(
                            "unsupported --downmix target '{other}' (expected stereo or mono)"
                        ));
                    }
                };
                i += 2;
            }
            "--lowpass" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --lowpass".to_owned())?;
                let hz: f64 = val
                    .parse()
                    .map_err(|_| format!("invalid --lowpass frequency '{val}'"))?;
                if !hz.is_finite() || hz <= 0.0 {
                    return Err(format!("--lowpass frequency must be positive, got {hz}"));
                }
                lowpass_hz = Some(hz);
                i += 2;
            }
            other => {
                return Err(format!("unknown audio-dsp option '{other}'"));
            }
        }
    }

    let raw = read_file_bounded(input_path)?;
    let mut audio = parse_wav(&raw)?;

    if let Some(target_layout) = downmix {
        let in_layout = infer_channel_layout(audio.channels, audio.channel_mask)?;
        let matrix = RematrixMatrix::build(in_layout, target_layout, RematrixParams::default())
            .map_err(|e| format!("failed to build rematrix: {e:?}"))?;
        let out_ch = target_layout.channel_count();
        let frames = audio.samples.len() / audio.channels;
        let mut mixed = vec![0.0_f64; frames * out_ch];
        mix_interleaved_f64(&matrix, &audio.samples, &mut mixed)
            .map_err(|e| format!("rematrix failed: {e:?}"))?;
        audio.samples = mixed;
        audio.channels = out_ch;
        audio.channel_mask = None;
    }

    if let Some(hz) = lowpass_hz {
        let mut biquad = Biquad::with_topology(
            FilterType::Lowpass,
            audio.sample_rate as f64,
            hz,
            BUTTERWORTH_Q,
            0.0,
            audio.channels,
            BiquadTopology::DirectForm2Transposed,
        )
        .map_err(|e| format!("failed to initialize lowpass filter: {e:?}"))?;
        biquad
            .process_interleaved_f64(&mut audio.samples)
            .map_err(|e| format!("lowpass filter failed: {e:?}"))?;
    }

    let out_bytes = encode_wav(&audio)?;
    fs::write(output_path, &out_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", output_path.display()))?;
    Ok(())
}

fn yuv420p_frame_layout(width: u32, height: u32) -> Result<(usize, usize, usize), String> {
    if width == 0 || height == 0 {
        return Err(format!(
            "invalid video dimensions {width}x{height} (must be non-zero)"
        ));
    }
    let y_len = (width as usize)
        .checked_mul(height as usize)
        .ok_or("frame luma size overflow")?;
    let uv_w = width.div_ceil(2) as usize;
    let uv_h = height.div_ceil(2) as usize;
    let uv_len = uv_w.checked_mul(uv_h).ok_or("frame chroma size overflow")?;
    let frame_bytes = y_len
        .checked_add(uv_len.checked_mul(2).ok_or("frame size overflow")?)
        .ok_or("frame size overflow")?;
    Ok((y_len, uv_len, frame_bytes))
}

#[cfg(test)]
fn encode_webm_bytes(raw_yuv: &[u8], width: u32, height: u32, fps: u32) -> Result<Vec<u8>, String> {
    if fps == 0 {
        return Err("--fps must be greater than 0".to_owned());
    }
    let (_y_len, _uv_len, frame_bytes) = yuv420p_frame_layout(width, height)?;
    if raw_yuv.is_empty() || !raw_yuv.len().is_multiple_of(frame_bytes) {
        return Err(format!(
            "input YUV420P size ({} bytes) is not a positive multiple of {width}x{height} frame size ({frame_bytes} bytes)",
            raw_yuv.len()
        ));
    }

    let default_duration_ns = 1_000_000_000u64 / fps as u64;
    let mut track = Track::new(1, TrackType::Video, "V_VP9");
    track.default_duration = Some(default_duration_ns);
    track.video = Some(VideoInfo {
        pixel_width: width as u64,
        pixel_height: height as u64,
        display_width: Some(width as u64),
        display_height: Some(height as u64),
        alpha_mode: None,
    });

    let mut muxer = Muxer::new(MuxerConfig {
        doc_type: DocType::WebM,
        timecode_scale: 1_000_000,
        muxing_app: "ffths-run".to_owned(),
        writing_app: "ffths-run".to_owned(),
        title: None,
        write_cues: true,
        max_cluster_duration_ms: 5_000,
    });
    muxer
        .add_track(track)
        .map_err(|e| format!("webm add_track failed: {e:?}"))?;

    let num_frames = raw_yuv.len() / frame_bytes;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 12);
    let mut encoded: Vec<Vec<u8>> = Vec::with_capacity(num_frames);
    for chunk in raw_yuv.chunks(frame_bytes * cores) {
        let count = chunk.len() / frame_bytes;
        let mut batch: Vec<Result<Vec<u8>, String>> = vec![Ok(Vec::new()); count];
        std::thread::scope(|s| {
            for (slot, frame_bytes_slice) in batch.iter_mut().zip(chunk.chunks_exact(frame_bytes)) {
                s.spawn(move || {
                    *slot = Vp9Yuv420Frame::from_packed(width, height, frame_bytes_slice)
                        .map_err(|e| format!("invalid YUV420P frame: {e}"))
                        .and_then(|frame| {
                            encode_intra_keyframe(&frame)
                                .map_err(|e| format!("VP9 encode failed: {e}"))
                        });
                });
            }
        });
        for item in batch {
            encoded.push(item?);
        }
    }

    for (idx, vp9_data) in encoded.into_iter().enumerate() {
        let pts_ns = ((idx as u128 * 1_000_000_000) / fps as u128) as i64;
        let next_pts_ns = (((idx + 1) as u128 * 1_000_000_000) / fps as u128) as i64;
        let duration_ns = (next_pts_ns - pts_ns) as u64;
        muxer
            .add_packet(Packet {
                track_number: 1,
                timestamp_ns: pts_ns,
                relative_timestamp: 0,
                duration_ns: Some(duration_ns),
                is_keyframe: true,
                is_discardable: false,
                is_invisible: false,
                lacing: Lacing::None,
                data: vp9_data,
            })
            .map_err(|e| format!("webm add_packet failed on frame {idx}: {e:?}"))?;
    }

    muxer
        .finish()
        .map_err(|e| format!("webm mux finish failed: {e:?}"))
}

fn encode_webm_alpha_bytes(
    raw_rgba: &[u8],
    width: u32,
    height: u32,
    fps: u32,
    q_idx: u8,
    rc_mode_sel: Option<RateControlMode>,
    gop: u32,
) -> Result<Vec<u8>, String> {
    if fps == 0 {
        return Err("fps must be > 0".to_owned());
    }
    let frame_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "RGBA frame size overflow".to_owned())?;
    if frame_bytes == 0 || raw_rgba.is_empty() || !raw_rgba.len().is_multiple_of(frame_bytes) {
        return Err(format!(
            "input length {} must be a non-zero multiple of RGBA frame size {frame_bytes}",
            raw_rgba.len()
        ));
    }
    let total_frames = raw_rgba.len() / frame_bytes;
    let gop_size = gop.max(1) as usize;
    let num_gops = total_frames.div_ceil(gop_size);
    let cores = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    let n_workers = num_gops.min(cores).clamp(1, 12);
    let next_gop = std::sync::atomic::AtomicUsize::new(0);
    let gop_results = std::sync::Mutex::new(
        (0..num_gops)
            .map(|_| None::<Result<Vec<WebmFrame>, String>>)
            .collect::<Vec<_>>(),
    );

    std::thread::scope(|s| {
        for _ in 0..n_workers {
            let next_gop = &next_gop;
            let gop_results = &gop_results;
            s.spawn(move || loop {
                let g = next_gop.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if g >= num_gops {
                    break;
                }
                let start_f = g * gop_size;
                let end_f = (start_f + gop_size).min(total_frames);
                let slice = &raw_rgba[start_f * frame_bytes..end_f * frame_bytes];
                let mut rc = rc_mode_sel.map(RateController::new);
                let mut prev_color: Option<Vp9Yuv420Buf> = None;
                let mut prev_alpha: Option<Vp9Yuv420Buf> = None;
                let mut out_frames = Vec::with_capacity(end_f - start_f);
                let mut err: Option<String> = None;
                for li in 0..(end_f - start_f) {
                    let chunk = &slice[li * frame_bytes..(li + 1) * frame_bytes];
                    let (color_buf, alpha_buf) = match rgba_to_yuva420(chunk, width, height) {
                        Ok(pair) => pair,
                        Err(e) => {
                            err = Some(format!(
                                "RGBA->YUVA420 failed at frame {}: {e}",
                                start_f + li
                            ));
                            break;
                        }
                    };
                    let is_key = li == 0;
                    let q_for_frame = match rc.as_ref() {
                        Some(controller) => controller.next_q(is_key, width, height),
                        None => q_idx,
                    };
                    let (color_pkt, color_rec) = if q_for_frame == 0 {
                        let res = if is_key {
                            encode_intra_keyframe(&color_buf.as_frame())
                        } else {
                            encode_inter_frame(
                                &color_buf.as_frame(),
                                &prev_color.as_ref().expect("prev_color").as_frame(),
                            )
                        };
                        match res {
                            Ok(pkt) => (pkt, color_buf),
                            Err(e) => {
                                err = Some(format!(
                                    "color encode failed at frame {}: {e}",
                                    start_f + li
                                ));
                                break;
                            }
                        }
                    } else {
                        let cfg = LossyConfig::new(q_for_frame);
                        let res = if is_key {
                            encode_intra_keyframe_lossy_cfg(&color_buf.as_frame(), cfg)
                        } else {
                            encode_inter_frame_lossy_cfg(
                                &color_buf.as_frame(),
                                &prev_color.as_ref().expect("prev_color").as_frame(),
                                cfg,
                            )
                        };
                        match res {
                            Ok(pair) => pair,
                            Err(e) => {
                                err = Some(format!(
                                    "color encode failed at frame {}: {e}",
                                    start_f + li
                                ));
                                break;
                            }
                        }
                    };
                    prev_color = Some(color_rec);

                    let (alpha_pkt, alpha_rec) = if q_for_frame == 0 {
                        let res = if is_key {
                            encode_intra_keyframe(&alpha_buf.as_frame())
                        } else {
                            encode_inter_frame(
                                &alpha_buf.as_frame(),
                                &prev_alpha.as_ref().expect("prev_alpha").as_frame(),
                            )
                        };
                        match res {
                            Ok(pkt) => (pkt, alpha_buf),
                            Err(e) => {
                                err = Some(format!(
                                    "alpha encode failed at frame {}: {e}",
                                    start_f + li
                                ));
                                break;
                            }
                        }
                    } else {
                        let cfg = LossyConfig::new(q_for_frame);
                        let res = if is_key {
                            encode_intra_keyframe_lossy_cfg(&alpha_buf.as_frame(), cfg)
                        } else {
                            encode_inter_frame_lossy_cfg(
                                &alpha_buf.as_frame(),
                                &prev_alpha.as_ref().expect("prev_alpha").as_frame(),
                                cfg,
                            )
                        };
                        match res {
                            Ok(pair) => pair,
                            Err(e) => {
                                err = Some(format!(
                                    "alpha encode failed at frame {}: {e}",
                                    start_f + li
                                ));
                                break;
                            }
                        }
                    };
                    prev_alpha = Some(alpha_rec);

                    if let Some(controller) = rc.as_mut() {
                        controller.update(is_key, color_pkt.len() + alpha_pkt.len());
                    }
                    let ts_ms = ((start_f + li) as u64 * 1000) / u64::from(fps);
                    out_frames.push(WebmFrame {
                        timestamp_ms: ts_ms,
                        is_keyframe: is_key,
                        color: color_pkt,
                        alpha: Some(alpha_pkt),
                    });
                }
                if let Ok(mut guard) = gop_results.lock() {
                    guard[g] = Some(match err {
                        Some(msg) => Err(msg),
                        None => Ok(out_frames),
                    });
                }
            });
        }
    });

    let gop_results = gop_results
        .into_inner()
        .map_err(|_| "internal error: alpha GOP mutex poisoned".to_owned())?;
    let mut all_frames = Vec::with_capacity(total_frames);
    for (g, res) in gop_results.into_iter().enumerate() {
        let frames =
            res.ok_or_else(|| format!("internal error: missing alpha GOP {g} result"))??;
        all_frames.extend(frames);
    }
    mux_webm_vp9(width, height, fps, 1, true, &all_frames)
        .map_err(|e| format!("WebM alpha mux failed: {e}"))
}

fn cmd_encode_webm_alpha(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: ffths-run encode-webm-alpha <input.rgba> <output.webm> --width W --height H [--fps 30] [--qindex 0..255] [--crf 0..63 | --bitrate KBPS --rc-mode cbr|vbr] [--gop 60]"
                .to_owned(),
        );
    }

    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut fps: u32 = 30;
    let mut qindex: u8 = 64;
    let mut crf: Option<u8> = None;
    let mut bitrate_kbps: Option<u32> = None;
    let mut rc_mode = BitrateMode::Vbr;
    let mut gop: u32 = 60;

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--width" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --width".to_owned())?;
                width = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --width value '{val}'"))?,
                );
                i += 2;
            }
            "--height" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --height".to_owned())?;
                height = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --height value '{val}'"))?,
                );
                i += 2;
            }
            "--fps" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --fps".to_owned())?;
                fps = val
                    .parse()
                    .map_err(|_| format!("invalid --fps value '{val}'"))?;
                i += 2;
            }
            "--qindex" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --qindex".to_owned())?;
                qindex = val
                    .parse()
                    .map_err(|_| format!("invalid --qindex value '{val}' (expected 0..=255)"))?;
                i += 2;
            }
            "--crf" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --crf".to_owned())?;
                let v: u8 = val
                    .parse()
                    .map_err(|_| format!("invalid --crf value '{val}' (expected 0..=63)"))?;
                if v > 63 {
                    return Err(format!("invalid --crf value '{val}' (expected 0..=63)"));
                }
                crf = Some(v);
                i += 2;
            }
            "--bitrate" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --bitrate".to_owned())?;
                let v: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid --bitrate value '{val}' (expected kbps > 0)"))?;
                if v == 0 {
                    return Err(format!(
                        "invalid --bitrate value '{val}' (expected kbps > 0)"
                    ));
                }
                bitrate_kbps = Some(v);
                i += 2;
            }
            "--rc-mode" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --rc-mode".to_owned())?;
                rc_mode = match val.as_str() {
                    "cbr" => BitrateMode::Cbr,
                    "vbr" => BitrateMode::Vbr,
                    other => {
                        return Err(format!(
                            "invalid --rc-mode value '{other}' (expected cbr|vbr)"
                        ));
                    }
                };
                i += 2;
            }
            "--gop" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --gop".to_owned())?;
                gop = val
                    .parse()
                    .map_err(|_| format!("invalid --gop value '{val}' (expected >= 1)"))?;
                if gop == 0 {
                    return Err("invalid --gop value '0' (expected >= 1)".to_owned());
                }
                i += 2;
            }
            other => return Err(format!("unknown encode-webm-alpha option '{other}'")),
        }
    }

    let width = width.ok_or_else(|| "encode-webm-alpha requires --width W".to_owned())?;
    let height = height.ok_or_else(|| "encode-webm-alpha requires --height H".to_owned())?;
    if width == 0 || height == 0 || fps == 0 {
        return Err("width, height, and fps must be > 0".to_owned());
    }
    let rc_mode_sel: Option<RateControlMode> = if let Some(kbps) = bitrate_kbps {
        Some(RateControlMode::TargetBitrate {
            bitrate_kbps: kbps,
            fps_num: core::num::NonZeroU32::new(fps).ok_or_else(|| "fps must be > 0".to_owned())?,
            fps_den: core::num::NonZeroU32::MIN,
            mode: rc_mode,
        })
    } else {
        crf.map(RateControlMode::Crf)
    };
    let effective_q = crf.map(crf_to_q).unwrap_or(qindex);
    let raw = read_file_bounded(input_path)?;
    let frame_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "RGBA frame size overflow".to_owned())?;
    if raw.is_empty() || raw.len() < frame_bytes {
        return Err(format!(
            "input '{}' contains 0 complete RGBA frames ({} bytes, need at least {frame_bytes})",
            input_path.display(),
            raw.len()
        ));
    }
    let frames = raw.len() / frame_bytes;
    let out = encode_webm_alpha_bytes(&raw, width, height, fps, effective_q, rc_mode_sel, gop)?;
    fs::write(output_path, &out)
        .map_err(|e| format!("failed to write '{}': {e}", output_path.display()))?;
    let mode_label = match rc_mode_sel {
        Some(RateControlMode::TargetBitrate {
            bitrate_kbps: kbps,
            mode: BitrateMode::Cbr,
            ..
        }) => format!("CBR {kbps} kbps"),
        Some(RateControlMode::TargetBitrate {
            bitrate_kbps: kbps,
            mode: BitrateMode::Vbr,
            ..
        }) => format!("VBR {kbps} kbps"),
        Some(RateControlMode::Crf(c)) => format!("CRF {c} (q={effective_q})"),
        _ if effective_q == 0 => "lossless".to_owned(),
        _ => format!("lossy q={effective_q}"),
    };
    let mut stdout = io::stdout().lock();
    let _ = writeln!(
        stdout,
        "encoded {frames} RGBA VP9+Alpha frames ({width}x{height}@{fps}fps, {mode_label}, gop={gop}) -> {} ({} bytes)",
        output_path.display(),
        out.len()
    );
    Ok(())
}

fn available_gop_budget_bytes() -> u64 {
    const HEADROOM: u64 = 1024 * 1024 * 1024; // 1 GiB reserved for OS and encoders
    const FALLBACK: u64 = 1024 * 1024 * 1024;
    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
            if let Some(avail) = parse_mem_available_bytes(&meminfo) {
                return avail.saturating_sub(HEADROOM);
            }
        }
    }
    FALLBACK
}

#[cfg(any(target_os = "linux", test))]
fn parse_mem_available_bytes(meminfo: &str) -> Option<u64> {
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb.saturating_mul(1024));
        }
    }
    None
}

fn cmd_encode_webm(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: ffths-run encode-webm <input.yuv> <output.webm> --width W --height H [--fps 30]"
                .to_owned(),
        );
    }

    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut fps: u32 = 30;
    let mut qindex: u8 = 0;
    let mut preset_set = false;
    let mut crf: Option<u8> = None;
    let mut bitrate_kbps: Option<u32> = None;
    let mut rc_mode = BitrateMode::Vbr;
    let mut tx_select = false;
    let mut tx_16x16 = false;
    let mut tx_32x32 = false;
    let mut intra_modes = false;
    let mut multi_ref = false;
    let mut altref_lag: usize = 0;
    let mut compound_hybrid = false;
    let mut adaptive_split = true;
    let mut fast_me = false;
    let mut no_lf = false;
    let mut subpel_me = false;
    let mut split_8x8 = false;
    let mut kf_boost: u8 = 0;
    let mut tiles_log2: u8 = 0;
    let mut uv_dc: i8 = 0;
    let mut uv_ac: i8 = 0;
    let mut quiet = false;

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--width" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --width".to_owned())?;
                width = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --width value '{val}'"))?,
                );
                i += 2;
            }
            "--height" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --height".to_owned())?;
                height = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --height value '{val}'"))?,
                );
                i += 2;
            }
            "--fps" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --fps".to_owned())?;
                fps = val
                    .parse()
                    .map_err(|_| format!("invalid --fps value '{val}'"))?;
                i += 2;
            }
            "--qindex" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --qindex".to_owned())?;
                qindex = val
                    .parse()
                    .map_err(|_| format!("invalid --qindex value '{val}' (expected 0..=255)"))?;
                i += 2;
            }
            "--crf" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --crf".to_owned())?;
                let v: u8 = val
                    .parse()
                    .map_err(|_| format!("invalid --crf value '{val}' (expected 0..=63)"))?;
                if v > 63 {
                    return Err(format!("invalid --crf value '{val}' (expected 0..=63)"));
                }
                crf = Some(v);
                i += 2;
            }
            "--bitrate" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --bitrate".to_owned())?;
                let v: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid --bitrate value '{val}' (expected kbps > 0)"))?;
                if v == 0 {
                    return Err(format!(
                        "invalid --bitrate value '{val}' (expected kbps > 0)"
                    ));
                }
                bitrate_kbps = Some(v);
                i += 2;
            }
            "--rc-mode" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --rc-mode".to_owned())?;
                rc_mode = match val.as_str() {
                    "cbr" => BitrateMode::Cbr,
                    "vbr" => BitrateMode::Vbr,
                    other => return Err(format!("invalid --rc-mode '{other}' (expected cbr|vbr)")),
                };
                i += 2;
            }
            "--tx-select" => {
                tx_select = true;
                i += 1;
            }
            "--tx-32x32" => {
                tx_32x32 = true;
                i += 1;
            }
            "--tx-16x16" => {
                tx_16x16 = true;
                i += 1;
            }
            "--intra-modes" => {
                intra_modes = true;
                i += 1;
            }
            "--multi-ref" => {
                multi_ref = true;
                i += 1;
            }
            "--altref-lag" => {
                let v = args.get(i + 1).ok_or("missing value for --altref-lag")?;
                altref_lag = v
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --altref-lag '{v}' (expected integer >= 0)"))?;
                i += 2;
            }
            "--compound-hybrid" => {
                compound_hybrid = true;
                i += 1;
            }
            "--adaptive-split" => {
                adaptive_split = true;
                i += 1;
            }
            "--no-adaptive-split" => {
                adaptive_split = false;
                i += 1;
            }
            "--fast" => {
                fast_me = true;
                i += 1;
            }
            "--tiles" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --tiles".to_owned())?;
                tiles_log2 = v
                    .parse::<u8>()
                    .ok()
                    .filter(|&n| n <= 1)
                    .ok_or_else(|| format!("invalid --tiles '{v}' (expected 0 or 1)"))?;
                i += 2;
            }
            "--uv-dc" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --uv-dc".to_owned())?;
                uv_dc = v
                    .parse::<i8>()
                    .ok()
                    .filter(|&n| (-15..=15).contains(&n))
                    .ok_or_else(|| format!("invalid --uv-dc '{v}' (expected -15..=15)"))?;
                i += 2;
            }
            "--uv-ac" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --uv-ac".to_owned())?;
                uv_ac = v
                    .parse::<i8>()
                    .ok()
                    .filter(|&n| (-15..=15).contains(&n))
                    .ok_or_else(|| format!("invalid --uv-ac '{v}' (expected -15..=15)"))?;
                i += 2;
            }
            "--preset" => {
                preset_set = true;
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --preset".to_owned())?;
                match val.as_str() {
                    "draft" => {
                        fast_me = true;
                        no_lf = false;
                        subpel_me = false;
                        adaptive_split = false;
                        split_8x8 = false;
                        tx_select = false;
                        tx_32x32 = false;
                        intra_modes = false;
                        kf_boost = 28;
                        uv_dc = -12;
                        uv_ac = -12;
                    }
                    "fast" => {
                        fast_me = true;
                        no_lf = false;
                        subpel_me = true;
                        adaptive_split = false;
                        split_8x8 = false;
                        tx_select = false;
                        tx_32x32 = false;
                        intra_modes = false;
                        kf_boost = 28;
                        uv_dc = -12;
                        uv_ac = -12;
                    }
                    "balanced" => {
                        fast_me = true;
                        no_lf = false;
                        subpel_me = true;
                        adaptive_split = true;
                        split_8x8 = false;
                        tx_select = true;
                        tx_32x32 = true;
                        intra_modes = false;
                        kf_boost = 28;
                        uv_dc = -12;
                        uv_ac = -12;
                    }
                    "quality" => {
                        fast_me = true;
                        no_lf = false;
                        subpel_me = true;
                        adaptive_split = true;
                        split_8x8 = false;
                        tx_select = true;
                        tx_32x32 = true;
                        intra_modes = false;
                        kf_boost = 0;
                        uv_dc = -15;
                        uv_ac = -15;
                    }
                    other => {
                        return Err(format!(
                            "invalid --preset '{other}' (expected draft|fast|balanced|quality)"
                        ));
                    }
                }
                i += 2;
            }
            "--subpel" => {
                subpel_me = true;
                i += 1;
            }
            "--split-8x8" => {
                split_8x8 = true;
                i += 1;
            }
            "--kf-boost" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --kf-boost".to_owned())?;
                kf_boost = val
                    .parse()
                    .map_err(|_| format!("invalid --kf-boost value '{val}' (expected 0..=200)"))?;
                if kf_boost > 200 {
                    return Err(format!(
                        "invalid --kf-boost value '{kf_boost}' (expected 0..=200)"
                    ));
                }
                i += 2;
            }
            "--no-lf" => {
                no_lf = true;
                i += 1;
            }
            "-q" | "--quiet" => {
                quiet = true;
                i += 1;
            }
            other => {
                return Err(format!("unknown encode-webm option '{other}'"));
            }
        }
    }

    let width = width.ok_or("missing required --width argument")?;
    let height = height.ok_or("missing required --height argument")?;
    if fps == 0 {
        return Err("--fps must be greater than 0".to_owned());
    }
    let (_, _, frame_bytes) = yuv420p_frame_layout(width, height)?;
    let file_len = fs::metadata(input_path)
        .map_err(|e| format!("failed to stat '{}': {e}", input_path.display()))?
        .len();
    if file_len == 0 || file_len % (frame_bytes as u64) != 0 {
        return Err(format!(
            "input YUV420P size ({file_len} bytes) is not a positive multiple of {width}x{height} frame size ({frame_bytes} bytes)"
        ));
    }

    if !quiet {
        eprintln!(
            "info: using CPU backend; experimental wgpu GPU backend available at https://github.com/sharriffajar/vp9rs-gpu"
        );
    }

    let default_duration_ns = 1_000_000_000u64 / fps as u64;
    let mut track = Track::new(1, TrackType::Video, "V_VP9");
    track.default_duration = Some(default_duration_ns);
    track.video = Some(VideoInfo {
        pixel_width: width as u64,
        pixel_height: height as u64,
        display_width: Some(width as u64),
        display_height: Some(height as u64),
        alpha_mode: None,
    });
    let mut muxer = Muxer::new(MuxerConfig {
        doc_type: DocType::WebM,
        timecode_scale: 1_000_000,
        muxing_app: "ffths-run".to_owned(),
        writing_app: "ffths-run".to_owned(),
        title: None,
        write_cues: true,
        max_cluster_duration_ms: 5_000,
    });
    muxer
        .add_track(track)
        .map_err(|e| format!("webm add_track failed: {e:?}"))?;

    use std::io::Read;
    let mut reader = fs::File::open(input_path)
        .map_err(|e| format!("failed to open '{}': {e}", input_path.display()))?;
    let total_frames = (file_len / (frame_bytes as u64)) as usize;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 12);
    const VP9_GOP: usize = 60;
    let mut idx = 0usize;
    // Rate control selection: --bitrate wins over --crf wins over --qindex.
    // With none given, the historic --qindex 0 lossless-ish path runs unchanged.
    let rc_mode_sel: Option<RateControlMode> = if let Some(kbps) = bitrate_kbps {
        Some(RateControlMode::TargetBitrate {
            bitrate_kbps: kbps,
            fps_num: core::num::NonZeroU32::new(fps).ok_or_else(|| "fps must be > 0".to_owned())?,
            fps_den: core::num::NonZeroU32::MIN,
            mode: rc_mode,
        })
    } else {
        crf.map(RateControlMode::Crf)
    };
    if qindex == 0 && rc_mode_sel.is_none() && preset_set {
        eprintln!(
            "warning: --preset is ignored in lossless mode (--qindex 0 without --crf/--bitrate)"
        );
    }
    if qindex > 0 || rc_mode_sel.is_some() {
        type GopPackets = Vec<(bool, Vec<u8>)>;
        use std::io::Seek;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Mutex;
        let gop_bytes = (frame_bytes as u64).saturating_mul(VP9_GOP as u64);
        let max_budget = available_gop_budget_bytes();
        let num_gops = total_frames.div_ceil(VP9_GOP);
        let gop_workers = max_budget
            .checked_div(gop_bytes)
            .unwrap_or(1)
            .clamp(1, cores as u64)
            .min(num_gops as u64) as usize;
        let next_gop = AtomicUsize::new(0);
        let abort = AtomicBool::new(false);
        let mut gop_results: Vec<Option<Result<GopPackets, String>>> =
            (0..num_gops).map(|_| None).collect();
        let results_mutex = Mutex::new(&mut gop_results);
        let worker_error: Mutex<Option<String>> = Mutex::new(None);
        std::thread::scope(|s| {
            for _ in 0..gop_workers {
                let next_gop = &next_gop;
                let abort = &abort;
                let results_mutex = &results_mutex;
                let worker_error = &worker_error;
                s.spawn(move || {
                    let mut worker_reader = match fs::File::open(input_path) {
                        Ok(f) => f,
                        Err(e) => {
                            abort.store(true, Ordering::Relaxed);
                            let mut err_guard =
                                worker_error.lock().unwrap_or_else(|e| e.into_inner());
                            if err_guard.is_none() {
                                *err_guard =
                                    Some(format!("failed to open '{}': {e}", input_path.display()));
                            }
                            return;
                        }
                    };
                    let gop_buf_len = match frame_bytes.checked_mul(VP9_GOP) {
                        Some(n) => n,
                        None => {
                            abort.store(true, Ordering::Relaxed);
                            let mut err_guard =
                                worker_error.lock().unwrap_or_else(|e| e.into_inner());
                            if err_guard.is_none() {
                                *err_guard = Some("GOP buffer size overflow".to_owned());
                            }
                            return;
                        }
                    };
                    let mut gop_buf = vec![0u8; gop_buf_len];
                    loop {
                        if abort.load(Ordering::Relaxed) {
                            break;
                        }
                        let g = next_gop.fetch_add(1, Ordering::Relaxed);
                        if g >= num_gops {
                            break;
                        }
                        let g_start = g * VP9_GOP;
                        let g_end = (g_start + VP9_GOP).min(total_frames);
                        let g_len = g_end - g_start;
                        let (Some(read_bytes), Some(byte_off)) = (
                            g_len.checked_mul(frame_bytes),
                            g_start
                                .checked_mul(frame_bytes)
                                .and_then(|v| u64::try_from(v).ok()),
                        ) else {
                            abort.store(true, Ordering::Relaxed);
                            results_mutex.lock().unwrap_or_else(|e| e.into_inner())[g] =
                                Some(Err(format!("GOP offset overflow at frame {g_start}")));
                            return;
                        };
                        if let Err(e) = worker_reader
                            .seek(std::io::SeekFrom::Start(byte_off))
                            .and_then(|_| worker_reader.read_exact(&mut gop_buf[..read_bytes]))
                        {
                            abort.store(true, Ordering::Relaxed);
                            results_mutex.lock().unwrap_or_else(|e| e.into_inner())[g] =
                                Some(Err(format!("failed to read GOP at frame {g_start}: {e}")));
                            return;
                        }
                        let g_slice = &gop_buf[..read_bytes];
                        let mut gop_res: Result<GopPackets, String> = Ok(Vec::new());
                        let slot = &mut gop_res;
                        // Each GOP runs independently in parallel, so each gets
                        // its own controller seeded from the global RC mode.
                        // Per-GOP independence means bitrate convergence is
                        // per GOP, not global across the whole stream.
                        let mut rc = rc_mode_sel.map(RateController::new);
                        let mut pkts = Vec::with_capacity(g_len);
                        let mut prev_rec: Option<Vp9Yuv420Buf> = None;
                        let mut golden_rec: Option<Vp9Yuv420Buf> = None;
                        let mut altref_rec: Option<Vp9Yuv420Buf> = None;
                        let mut altref_target: Option<usize> = None;
                        let mut prev_mi_state: Option<vp9rs_core::PrevFrameMiState> = None;
                        let mut g_slot: u8 = 1;
                        let mut a_slot: u8 = 2;
                        let mut aborted = false;
                        for li in 0..g_len {
                            let is_key = li == 0;
                            if altref_lag > 0 && !is_key && altref_target == Some(li) {
                                // Emit 1-byte show_existing_frame(slot 2); decoder does NOT
                                // refresh LAST (slot 0), so prev_rec stays at frame li - 1.
                                let show_pkt = match build_show_existing_frame_packet(2) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        *slot = Err(format!("show_existing_frame failed: {e}"));
                                        aborted = true;
                                        break;
                                    }
                                };
                                if let Some(controller) = rc.as_mut() {
                                    controller.update(false, show_pkt.len());
                                }
                                altref_target = None;
                                pkts.push((false, show_pkt));
                                // Show-existing frames do NOT update the
                                // decoder's prev_frame (REF_FRAME_MVPAIR):
                                // prev_frame_mvs keeps pointing at the last
                                // DECODED frame, so prev_mi_state is unchanged.
                                continue;
                            }

                            let cur_slice = &g_slice[li * frame_bytes..(li + 1) * frame_bytes];
                            let cur = match Vp9Yuv420Frame::from_packed(width, height, cur_slice) {
                                Ok(f) => f,
                                Err(e) => {
                                    *slot = Err(format!("invalid YUV420P frame: {e}"));
                                    aborted = true;
                                    break;
                                }
                            };
                            let q_for_frame = match rc.as_ref() {
                                Some(controller) => controller.next_q(is_key, width, height),
                                None => qindex,
                            };
                            let q_for_frame = if is_key && kf_boost > 0 && q_for_frame > 0 {
                                q_for_frame.saturating_sub(kf_boost).max(8)
                            } else {
                                q_for_frame
                            };
                            let mut cfg = LossyConfig::new(q_for_frame);
                            cfg.tx_select = tx_select;
                            cfg.tx_16x16 = tx_16x16 && !tx_select;
                            cfg.tx_32x32 = tx_32x32;
                            cfg.intra_modes = intra_modes;
                            cfg.adaptive_split = adaptive_split;
                            cfg.fast_me = fast_me;
                            cfg.subpel_me = subpel_me;
                            cfg.split_8x8 = split_8x8;
                            if no_lf {
                                cfg.loop_filter_level = 0;
                            }

                            // Lookahead hidden ALTREF (slot 2) packed into a WebM-safe superframe
                            // with the current visible frame. Slot 1 stays pinned to the keyframe.
                            let mut hidden_alt_pkt: Option<Vec<u8>> = None;
                            if altref_lag > 0
                                && !is_key
                                && altref_target.is_none()
                                && li + altref_lag < g_len
                            {
                                let t_li = li + altref_lag;
                                let t_slice =
                                    &g_slice[t_li * frame_bytes..(t_li + 1) * frame_bytes];
                                let t_frame =
                                    match Vp9Yuv420Frame::from_packed(width, height, t_slice) {
                                        Ok(f) => f,
                                        Err(e) => {
                                            *slot =
                                                Err(format!("invalid altref YUV420P frame: {e}"));
                                            aborted = true;
                                            break;
                                        }
                                    };
                                let mut alt_cfg = cfg;
                                alt_cfg.q_idx = q_for_frame.saturating_sub(4).max(1);
                                let prev = prev_rec.as_ref().unwrap().as_frame();
                                match encode_inter_frame_lossy_refs_show_state(
                                    &t_frame,
                                    &prev,
                                    None,
                                    None,
                                    [0, 1, 2],
                                    0x04,
                                    false,
                                    alt_cfg,
                                    None,
                                ) {
                                    Ok((pkt, rec, _st)) => {
                                        if let Some(controller) = rc.as_mut() {
                                            controller.update(false, pkt.len());
                                        }
                                        hidden_alt_pkt = Some(pkt);
                                        altref_rec = Some(rec);
                                        altref_target = Some(t_li);
                                        // The visible frame immediately after a hidden ALTREF has
                                        // last_show_frame == 0 in the decoder, so use_prev_frame_mvs = 0.
                                        prev_mi_state = None;
                                    }
                                    Err(e) => {
                                        *slot = Err(format!("hidden ALTREF encode failed: {e}"));
                                        aborted = true;
                                        break;
                                    }
                                }
                            }

                            let update_g = altref_lag == 0 && multi_ref && !is_key && li % 12 == 0;
                            let next_g = if g_slot == 1 { 2 } else { 1 };
                            let res = if is_key {
                                // The decoder's `use_prev_frame_mvs` is off when the
                                // previous shown frame is a keyframe.
                                prev_mi_state = None;
                                if uv_dc != 0 || uv_ac != 0 {
                                    encode_intra_keyframe_lossy_tiled_chroma(
                                        &cur, cfg, tiles_log2, uv_dc, uv_ac,
                                    )
                                    .map_err(|e| {
                                        format!("VP9 lossy chroma keyframe encode failed: {e}")
                                    })
                                } else if tiles_log2 > 0 {
                                    encode_intra_keyframe_lossy_tiled(&cur, cfg, tiles_log2)
                                        .map_err(|e| {
                                            format!("VP9 lossy tiled keyframe encode failed: {e}")
                                        })
                                } else {
                                    encode_intra_keyframe_lossy_cfg(&cur, cfg).map_err(|e| {
                                        format!("VP9 lossy keyframe encode failed: {e}")
                                    })
                                }
                            } else if altref_lag > 0 {
                                let prev = prev_rec.as_ref().unwrap().as_frame();
                                let golden = golden_rec.as_ref().map(|b| b.as_frame());
                                let altref = altref_rec.as_ref().map(|b| b.as_frame());
                                if compound_hybrid && altref.is_some() {
                                    encode_inter_frame_lossy_refs_hybrid_state(
                                        &cur,
                                        &prev,
                                        golden.as_ref(),
                                        altref.as_ref().unwrap(),
                                        [0, 1, 2],
                                        0x01,
                                        true,
                                        cfg,
                                        prev_mi_state.as_ref(),
                                    )
                                    .map(|(pkt, rec, st)| {
                                        prev_mi_state = Some(st);
                                        (pkt, rec)
                                    })
                                    .map_err(|e| {
                                        format!("VP9 lossy hybrid compound encode failed: {e}")
                                    })
                                } else {
                                    encode_inter_frame_lossy_refs_state(
                                        &cur,
                                        &prev,
                                        golden.as_ref(),
                                        altref.as_ref(),
                                        [0, 1, 2],
                                        0x01,
                                        cfg,
                                        prev_mi_state.as_ref(),
                                    )
                                    .map(|(pkt, rec, st)| {
                                        prev_mi_state = Some(st);
                                        (pkt, rec)
                                    })
                                    .map_err(|e| {
                                        format!("VP9 lossy altref-P encode failed: {e}")
                                    })
                                }
                            } else if multi_ref {
                                let prev = prev_rec.as_ref().unwrap().as_frame();
                                let golden = golden_rec.as_ref().map(|b| b.as_frame());
                                let altref = altref_rec.as_ref().map(|b| b.as_frame());
                                // Invariant: refresh writes the current frame to `next_g` before
                                // rotation sets `a_slot = old g_slot`, so after the first rotation
                                // ALTREF always holds the previous GOLDEN anchor. Before li == 12,
                                // slot 2 still holds the keyframe and altref_rec is intentionally None.
                                let refresh = 0x01u8 | if update_g { 1u8 << next_g } else { 0 };
                                encode_inter_frame_lossy_refs_state(
                                    &cur,
                                    &prev,
                                    golden.as_ref(),
                                    altref.as_ref(),
                                    [0, g_slot, a_slot],
                                    refresh,
                                    cfg,
                                    prev_mi_state.as_ref(),
                                )
                                .map(|(pkt, rec, st)| {
                                    prev_mi_state = Some(st);
                                    (pkt, rec)
                                })
                                .map_err(|e| format!("VP9 lossy multi-ref encode failed: {e}"))
                            } else {
                                let prev = prev_rec.as_ref().unwrap().as_frame();
                                if uv_dc != 0 || uv_ac != 0 {
                                    encode_inter_frame_lossy_tiled_chroma(
                                        &cur, &prev, cfg, tiles_log2, uv_dc, uv_ac,
                                    )
                                    .map_err(|e| {
                                        format!("VP9 lossy chroma inter encode failed: {e}")
                                    })
                                } else if tiles_log2 > 0 {
                                    encode_inter_frame_lossy_tiled(&cur, &prev, cfg, tiles_log2)
                                        .map_err(|e| {
                                            format!("VP9 lossy tiled inter encode failed: {e}")
                                        })
                                } else {
                                    encode_inter_frame_lossy_cfg(&cur, &prev, cfg)
                                        .map_err(|e| format!("VP9 lossy inter encode failed: {e}"))
                                }
                            };
                            match res {
                                Ok((vp9_data, rec)) => {
                                    if let Some(controller) = rc.as_mut() {
                                        controller.update(is_key, vp9_data.len());
                                    }
                                    if altref_lag > 0 {
                                        if is_key {
                                            golden_rec = Some(rec.clone());
                                            altref_rec = None;
                                            altref_target = None;
                                        }
                                    } else if multi_ref {
                                        if is_key {
                                            golden_rec = Some(rec.clone());
                                            altref_rec = None;
                                            g_slot = 1;
                                            a_slot = 2;
                                        } else if update_g {
                                            altref_rec = golden_rec.take();
                                            a_slot = g_slot;
                                            golden_rec = Some(rec.clone());
                                            g_slot = next_g;
                                        }
                                    }
                                    prev_rec = Some(rec);
                                    let final_pkt = if let Some(alt_pkt) = hidden_alt_pkt {
                                        match build_superframe(&[&alt_pkt, &vp9_data]) {
                                            Ok(sf) => sf,
                                            Err(e) => {
                                                *slot = Err(format!(
                                                    "VP9 superframe build failed: {e}"
                                                ));
                                                aborted = true;
                                                break;
                                            }
                                        }
                                    } else {
                                        vp9_data
                                    };
                                    pkts.push((is_key, final_pkt));
                                }
                                Err(e) => {
                                    *slot = Err(e);
                                    aborted = true;
                                    break;
                                }
                            }
                        }
                        if !aborted {
                            *slot = Ok(pkts);
                        }
                        let is_err = slot.is_err();
                        results_mutex.lock().unwrap_or_else(|e| e.into_inner())[g] = Some(gop_res);
                        if is_err {
                            abort.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                });
            }
        });
        if let Some(err) = worker_error.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return Err(err);
        }
        for gop_res in gop_results {
            let pkts =
                gop_res.unwrap_or_else(|| Err("internal error: missing GOP result".to_owned()))?;
            for (is_key, vp9_data) in pkts {
                let pts_ns = ((idx as u128 * 1_000_000_000) / fps as u128) as i64;
                let next_pts_ns = (((idx + 1) as u128 * 1_000_000_000) / fps as u128) as i64;
                let duration_ns = (next_pts_ns - pts_ns) as u64;
                muxer
                    .add_packet(Packet {
                        track_number: 1,
                        timestamp_ns: pts_ns,
                        relative_timestamp: 0,
                        duration_ns: Some(duration_ns),
                        is_keyframe: is_key,
                        is_discardable: false,
                        is_invisible: false,
                        lacing: Lacing::None,
                        data: vp9_data,
                    })
                    .map_err(|e| format!("webm add_packet failed on frame {idx}: {e:?}"))?;
                idx += 1;
            }
        }
    } else {
        let batch_len = frame_bytes
            .checked_mul(cores.min(total_frames))
            .ok_or_else(|| "batch buffer size overflow".to_owned())?;
        let mut batch_buf = vec![0u8; batch_len];
        let mut prev_buf = vec![0u8; frame_bytes];
        let mut has_prev = false;
        while idx < total_frames {
            let count = cores.min(total_frames - idx);
            let bytes = count
                .checked_mul(frame_bytes)
                .ok_or_else(|| "frame batch byte count overflow".to_owned())?;
            reader
                .read_exact(&mut batch_buf[..bytes])
                .map_err(|e| format!("failed to read frame batch at {idx}: {e}"))?;
            let batch_slice = &batch_buf[..bytes];
            let prev_slice = if has_prev {
                Some(prev_buf.as_slice())
            } else {
                None
            };
            let mut results: Vec<Result<(bool, Vec<u8>), String>> =
                (0..count).map(|_| Ok((false, Vec::new()))).collect();
            std::thread::scope(|s| {
                for (local_i, slot) in results.iter_mut().enumerate() {
                    let global_i = idx + local_i;
                    let cur_slice =
                        &batch_slice[local_i * frame_bytes..(local_i + 1) * frame_bytes];
                    let ref_slice = if local_i > 0 {
                        Some(&batch_slice[(local_i - 1) * frame_bytes..local_i * frame_bytes])
                    } else {
                        prev_slice
                    };
                    s.spawn(move || {
                        let is_key = global_i.is_multiple_of(VP9_GOP) || ref_slice.is_none();
                        let cur = match Vp9Yuv420Frame::from_packed(width, height, cur_slice) {
                            Ok(f) => f,
                            Err(e) => {
                                *slot = Err(format!("invalid YUV420P frame: {e}"));
                                return;
                            }
                        };
                        *slot = if is_key {
                            encode_intra_keyframe(&cur)
                                .map(|d| (true, d))
                                .map_err(|e| format!("VP9 encode failed: {e}"))
                        } else {
                            match Vp9Yuv420Frame::from_packed(width, height, ref_slice.unwrap()) {
                                Ok(prev) => encode_inter_frame(&cur, &prev)
                                    .map(|d| (false, d))
                                    .map_err(|e| format!("VP9 inter encode failed: {e}")),
                                Err(e) => Err(format!("invalid prev YUV420P frame: {e}")),
                            }
                        };
                    });
                }
            });
            prev_buf.copy_from_slice(&batch_slice[(count - 1) * frame_bytes..count * frame_bytes]);
            has_prev = true;
            for item in results {
                let (is_keyframe, vp9_data) = item?;
                let pts_ns = ((idx as u128 * 1_000_000_000) / fps as u128) as i64;
                let next_pts_ns = (((idx + 1) as u128 * 1_000_000_000) / fps as u128) as i64;
                let duration_ns = (next_pts_ns - pts_ns) as u64;
                muxer
                    .add_packet(Packet {
                        track_number: 1,
                        timestamp_ns: pts_ns,
                        relative_timestamp: 0,
                        duration_ns: Some(duration_ns),
                        is_keyframe,
                        is_discardable: false,
                        is_invisible: false,
                        lacing: Lacing::None,
                        data: vp9_data,
                    })
                    .map_err(|e| format!("webm add_packet failed on frame {idx}: {e:?}"))?;
                idx += 1;
            }
        }
    }

    let webm_bytes = muxer
        .finish()
        .map_err(|e| format!("webm mux finish failed: {e:?}"))?;
    fs::write(output_path, &webm_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", output_path.display()))?;
    Ok(())
}

#[cfg(all(feature = "h264", test))]
#[allow(clippy::too_many_arguments)]
fn encode_h264_bytes(
    raw_yuv: &[u8],
    width: u32,
    height: u32,
    qp: u8,
    lossless: bool,
    intra_only: bool,
    gop: u32,
    preset: H264Preset,
) -> Result<Vec<u8>, String> {
    let (y_len, uv_len, frame_bytes) = yuv420p_frame_layout(width, height)?;
    if raw_yuv.is_empty() || !raw_yuv.len().is_multiple_of(frame_bytes) {
        return Err(format!(
            "input YUV420P size ({} bytes) is not a positive multiple of {width}x{height} frame size ({frame_bytes} bytes)",
            raw_yuv.len()
        ));
    }

    let (mode, effective_qp) = if lossless || qp == 0 {
        (EncodeMode::IPcm, 0)
    } else if intra_only {
        (EncodeMode::I16x16Cavlc, qp)
    } else {
        (EncodeMode::I16x16Inter, qp)
    };
    let config = H264EncoderConfig {
        width,
        height,
        qp: effective_qp,
        mode,
    };
    let mut encoder =
        H264Encoder::new(config).map_err(|e| format!("H.264 encoder init failed: {e}"))?;
    encoder.set_preset(preset);
    if mode == EncodeMode::I16x16Inter {
        encoder.set_keyframe_interval(gop.max(1));
    }

    let mut out = Vec::new();
    for (idx, frame_slice) in raw_yuv.chunks_exact(frame_bytes).enumerate() {
        let frame = H264Yuv420Frame {
            y: &frame_slice[..y_len],
            u: &frame_slice[y_len..y_len + uv_len],
            v: &frame_slice[y_len + uv_len..frame_bytes],
        };
        encoder
            .encode_frame(frame, &mut out)
            .map_err(|e| format!("H.264 encode failed on frame {idx}: {e}"))?;
    }
    Ok(out)
}

#[cfg(feature = "h264")]
fn cmd_encode_h264(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: ffths-run encode-h264 <input.yuv> <output.h264> --width W --height H [--fps 30] [--qp 28] [--lossless] [--intra] [--gop 60] [--preset ultrafast|balanced|quality]"
                .to_owned(),
        );
    }

    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut fps: u32 = 30;
    let mut qp: u8 = 28;
    let mut lossless = false;
    let mut intra_only = false;
    let mut gop: u32 = 60;
    let mut preset = H264Preset::Balanced;

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--width" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --width".to_owned())?;
                width = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --width value '{val}'"))?,
                );
                i += 2;
            }
            "--height" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --height".to_owned())?;
                height = Some(
                    val.parse()
                        .map_err(|_| format!("invalid --height value '{val}'"))?,
                );
                i += 2;
            }
            "--fps" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --fps".to_owned())?;
                fps = val
                    .parse()
                    .map_err(|_| format!("invalid --fps value '{val}'"))?;
                i += 2;
            }
            "--qp" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --qp".to_owned())?;
                qp = val
                    .parse()
                    .map_err(|_| format!("invalid --qp value '{val}'"))?;
                i += 2;
            }
            "--lossless" => {
                lossless = true;
                i += 1;
            }
            "--intra" => {
                intra_only = true;
                i += 1;
            }
            "--gop" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --gop".to_owned())?;
                gop = val
                    .parse()
                    .map_err(|_| format!("invalid --gop value '{val}'"))?;
                i += 2;
            }
            "--preset" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --preset".to_owned())?;
                preset = match val.as_str() {
                    "ultrafast" => H264Preset::Ultrafast,
                    "balanced" => H264Preset::Balanced,
                    "quality" => H264Preset::Quality,
                    other => {
                        return Err(format!(
                            "invalid --preset value '{other}' (expected ultrafast, balanced, or quality)"
                        ));
                    }
                };
                i += 2;
            }
            other => {
                return Err(format!("unknown encode-h264 option '{other}'"));
            }
        }
    }

    if fps == 0 {
        return Err("--fps must be greater than 0".to_owned());
    }
    let width = width.ok_or("missing required --width argument")?;
    let height = height.ok_or("missing required --height argument")?;
    let (y_len, uv_len, frame_bytes) = yuv420p_frame_layout(width, height)?;
    let file_len = fs::metadata(input_path)
        .map_err(|e| format!("failed to stat '{}': {e}", input_path.display()))?
        .len();
    if file_len == 0 || file_len % (frame_bytes as u64) != 0 {
        return Err(format!(
            "input YUV420P size ({file_len} bytes) is not a positive multiple of {width}x{height} frame size ({frame_bytes} bytes)"
        ));
    }

    let (mode, effective_qp) = if lossless || qp == 0 {
        (EncodeMode::IPcm, 0)
    } else if intra_only {
        (EncodeMode::I16x16Cavlc, qp)
    } else {
        (EncodeMode::I16x16Inter, qp)
    };
    let config = H264EncoderConfig {
        width,
        height,
        qp: effective_qp,
        mode,
    };
    let mut encoder =
        H264Encoder::new(config).map_err(|e| format!("H.264 encoder init failed: {e}"))?;
    encoder.set_preset(preset);
    if mode == EncodeMode::I16x16Inter {
        encoder.set_keyframe_interval(gop.max(1));
    }

    use std::io::{Read, Write};
    let mut reader = fs::File::open(input_path)
        .map_err(|e| format!("failed to open '{}': {e}", input_path.display()))?;
    let mut writer = fs::File::create(output_path)
        .map_err(|e| format!("failed to create '{}': {e}", output_path.display()))?;
    let mut frame_buf = vec![0u8; frame_bytes];
    let mut pkt_buf = Vec::with_capacity(64 * 1024);
    let num_frames = file_len / (frame_bytes as u64);
    for idx in 0..num_frames {
        reader
            .read_exact(&mut frame_buf)
            .map_err(|e| format!("failed to read frame {idx}: {e}"))?;
        let frame = H264Yuv420Frame {
            y: &frame_buf[..y_len],
            u: &frame_buf[y_len..y_len + uv_len],
            v: &frame_buf[y_len + uv_len..frame_bytes],
        };
        pkt_buf.clear();
        encoder
            .encode_frame(frame, &mut pkt_buf)
            .map_err(|e| format!("H.264 encode failed on frame {idx}: {e}"))?;
        writer
            .write_all(&pkt_buf)
            .map_err(|e| format!("failed to write '{}': {e}", output_path.display()))?;
    }
    Ok(())
}

#[cfg(not(feature = "h264"))]
fn cmd_encode_h264(_args: &[String]) -> Result<(), String> {
    Err(
        "encode-h264 is disabled in the default royalty-free build. Rebuild with `--features h264` to enable this opt-in, source-only research encoder (subject to H.264/AVC patent notice)."
            .to_owned(),
    )
}

fn infer_channel_layout(
    channels: usize,
    channel_mask: Option<u32>,
) -> Result<ChannelLayout, String> {
    if let Some(mask) = channel_mask {
        if mask != 0 {
            if let Ok(layout) = ChannelLayout::from_mask(mask as u64) {
                if layout.channel_count() == channels {
                    return Ok(layout);
                }
            }
        }
    }
    match channels {
        1 => Ok(ChannelLayout::MONO),
        2 => Ok(ChannelLayout::STEREO),
        3 => Ok(ChannelLayout::SURROUND_2_1),
        4 => Ok(ChannelLayout::QUAD),
        5 => Ok(ChannelLayout::SURROUND_5_0),
        6 => Ok(ChannelLayout::SURROUND_5_1),
        7 => Ok(ChannelLayout::SURROUND_6_1),
        8 => Ok(ChannelLayout::SURROUND_7_1),
        other => Err(format!("cannot infer channel layout for {other} channels")),
    }
}

fn parse_wav(data: &[u8]) -> Result<WavAudio, String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("invalid WAV header (expected RIFF/WAVE)".to_owned());
    }

    let mut pos = 12usize;
    let mut sample_rate: Option<u32> = None;
    let mut channels: Option<usize> = None;
    let mut channel_mask: Option<u32> = None;
    let mut format: Option<WavSampleFormat> = None;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let chunk_id = &data[pos..pos + 4];
        let chunk_size =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
        pos += 8;
        let payload_end = pos
            .checked_add(chunk_size)
            .ok_or("WAV chunk size overflow")?;
        if payload_end > data.len() {
            return Err("truncated WAV chunk".to_owned());
        }
        let payload = &data[pos..payload_end];

        match chunk_id {
            b"fmt " => {
                if payload.len() < 16 {
                    return Err("WAV fmt chunk too small".to_owned());
                }
                let audio_fmt = u16::from_le_bytes([payload[0], payload[1]]);
                let ch = u16::from_le_bytes([payload[2], payload[3]]) as usize;
                let sr = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                let bits = u16::from_le_bytes([payload[14], payload[15]]);
                if ch == 0 || sr == 0 {
                    return Err("invalid WAV channel count or sample rate".to_owned());
                }
                let parsed_fmt = match (audio_fmt, bits) {
                    (WAV_FMT_PCM, 16) => WavSampleFormat::Pcm16,
                    (WAV_FMT_IEEE_FLOAT, 32) => WavSampleFormat::Float32,
                    (WAV_FMT_EXTENSIBLE, _) => {
                        if payload.len() < 40 {
                            return Err("WAV EXTENSIBLE fmt chunk too small".to_owned());
                        }
                        let mask = u32::from_le_bytes([
                            payload[20],
                            payload[21],
                            payload[22],
                            payload[23],
                        ]);
                        channel_mask = Some(mask);
                        let subfmt = &payload[24..40];
                        if subfmt == GUID_SUBTYPE_PCM && bits == 16 {
                            WavSampleFormat::Pcm16
                        } else if subfmt == GUID_SUBTYPE_IEEE_FLOAT && bits == 32 {
                            WavSampleFormat::Float32
                        } else {
                            return Err(format!("unsupported WAV EXTENSIBLE format (bits={bits})"));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "unsupported WAV format tag {audio_fmt} with {bits} bits/sample"
                        ));
                    }
                };
                sample_rate = Some(sr);
                channels = Some(ch);
                format = Some(parsed_fmt);
            }
            b"data" => {
                data_slice = Some(payload);
            }
            _ => {}
        }

        // RIFF chunks are padded to an even byte boundary.
        pos = payload_end + (chunk_size & 1);
    }

    let sample_rate = sample_rate.ok_or("missing WAV fmt chunk")?;
    let channels = channels.ok_or("missing WAV fmt chunk")?;
    let format = format.ok_or("missing WAV fmt chunk")?;
    let pcm = data_slice.ok_or("missing WAV data chunk")?;

    let bytes_per_sample = match format {
        WavSampleFormat::Pcm16 => 2,
        WavSampleFormat::Float32 => 4,
    };
    let frame_bytes = channels
        .checked_mul(bytes_per_sample)
        .ok_or("WAV frame size overflow")?;
    if pcm.len() % frame_bytes != 0 {
        return Err("WAV data length is not a multiple of frame size".to_owned());
    }

    let sample_count = pcm.len() / bytes_per_sample;
    let mut samples = Vec::with_capacity(sample_count);
    match format {
        WavSampleFormat::Pcm16 => {
            for &chunk in pcm.as_chunks::<2>().0 {
                let s = i16::from_le_bytes(chunk);
                samples.push(s as f64 / 32768.0);
            }
        }
        WavSampleFormat::Float32 => {
            for &chunk in pcm.as_chunks::<4>().0 {
                let s = f32::from_le_bytes(chunk);
                samples.push(s as f64);
            }
        }
    }

    Ok(WavAudio {
        sample_rate,
        channels,
        channel_mask,
        format,
        samples,
    })
}

fn encode_wav(audio: &WavAudio) -> Result<Vec<u8>, String> {
    let ch = u16::try_from(audio.channels).map_err(|_| "channel count exceeds u16")?;
    let (format_tag, bits_per_sample, bytes_per_sample): (u16, u16, usize) = match audio.format {
        WavSampleFormat::Pcm16 => (WAV_FMT_PCM, 16, 2),
        WavSampleFormat::Float32 => (WAV_FMT_IEEE_FLOAT, 32, 4),
    };
    let block_align = ch
        .checked_mul(bits_per_sample / 8)
        .ok_or("WAV block_align overflow")?;
    let byte_rate = audio
        .sample_rate
        .checked_mul(block_align as u32)
        .ok_or("WAV byte_rate overflow")?;
    let data_bytes = audio
        .samples
        .len()
        .checked_mul(bytes_per_sample)
        .ok_or("WAV data size overflow")?;
    let data_size_u32 =
        u32::try_from(data_bytes).map_err(|_| "WAV output exceeds 4 GiB RIFF limit")?;
    let riff_size = 36u32
        .checked_add(data_size_u32)
        .ok_or("WAV RIFF size overflow")?;

    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&format_tag.to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&audio.sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size_u32.to_le_bytes());

    match audio.format {
        WavSampleFormat::Pcm16 => {
            for &s in &audio.samples {
                let clamped = (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                out.extend_from_slice(&clamped.to_le_bytes());
            }
        }
        WavSampleFormat::Float32 => {
            for &s in &audio.samples {
                out.extend_from_slice(&(s as f32).to_le_bytes());
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mkvrs_core::{Lacing, Packet, Track, TrackType, VideoInfo};

    #[test]
    fn wav_pcm16_roundtrip() {
        let orig = WavAudio {
            sample_rate: 48_000,
            channels: 2,
            channel_mask: None,
            format: WavSampleFormat::Pcm16,
            samples: vec![0.0, 0.25, -0.25, 0.5, -0.5, 0.75],
        };
        let encoded = encode_wav(&orig).unwrap();
        let decoded = parse_wav(&encoded).unwrap();
        assert_eq!(decoded.sample_rate, 48_000);
        assert_eq!(decoded.channels, 2);
        assert_eq!(decoded.format, WavSampleFormat::Pcm16);
        assert_eq!(decoded.samples.len(), orig.samples.len());
        for (a, b) in orig.samples.iter().zip(decoded.samples.iter()) {
            assert!((a - b).abs() < 1e-4, "expected {a}, got {b}");
        }
    }

    #[test]
    fn wav_float32_roundtrip() {
        let orig = WavAudio {
            sample_rate: 44_100,
            channels: 2,
            channel_mask: None,
            format: WavSampleFormat::Float32,
            samples: vec![0.0, 0.125, -0.375, 0.9],
        };
        let encoded = encode_wav(&orig).unwrap();
        let decoded = parse_wav(&encoded).unwrap();
        assert_eq!(decoded.sample_rate, 44_100);
        assert_eq!(decoded.channels, 2);
        assert_eq!(decoded.format, WavSampleFormat::Float32);
        for (a, b) in orig.samples.iter().zip(decoded.samples.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn downmix_51_to_stereo_and_lowpass() {
        let sr = 48_000.0;
        let frames = 2048;
        let mut samples = Vec::with_capacity(frames * 6);
        for n in 0..frames {
            let t = n as f64 / sr;
            let low = (2.0 * std::f64::consts::PI * 200.0 * t).sin() * 0.4;
            let high = (2.0 * std::f64::consts::PI * 8000.0 * t).sin() * 0.4;
            // FL, FR, FC, LFE, BL, BR
            samples.extend_from_slice(&[low + high, low + high, 0.0, 0.0, 0.0, 0.0]);
        }

        let matrix = RematrixMatrix::build(
            ChannelLayout::SURROUND_5_1,
            ChannelLayout::STEREO,
            RematrixParams::default(),
        )
        .unwrap();
        let mut out = vec![0.0_f64; frames * 2];
        mix_interleaved_f64(&matrix, &samples, &mut out).unwrap();

        let mut biquad = Biquad::with_topology(
            FilterType::Lowpass,
            sr,
            1000.0,
            BUTTERWORTH_Q,
            0.0,
            2,
            BiquadTopology::DirectForm2Transposed,
        )
        .unwrap();
        biquad.process_interleaved_f64(&mut out).unwrap();

        // Check steady-state energy is finite and attenuated at high frequencies
        let tail = &out[1024 * 2..];
        let rms = (tail.iter().map(|s| s * s).sum::<f64>() / tail.len() as f64).sqrt();
        assert!(rms > 0.05 && rms < 0.45, "unexpected RMS {rms}");
    }

    #[test]
    fn mkv_remux_preserves_tracks_and_packets() {
        let mut muxer = Muxer::new(MuxerConfig::default());
        let mut track = Track::new(1, TrackType::Video, "V_MPEG4/ISO/AVC");
        track.video = Some(VideoInfo {
            pixel_width: 64,
            pixel_height: 64,
            display_width: None,
            display_height: None,
            alpha_mode: None,
        });
        muxer.add_track(track).unwrap();
        muxer
            .add_packet(Packet {
                track_number: 1,
                timestamp_ns: 0,
                relative_timestamp: 0,
                duration_ns: Some(40_000_000),
                is_keyframe: true,
                is_discardable: false,
                is_invisible: false,
                lacing: Lacing::None,
                data: vec![0xAA; 16],
            })
            .unwrap();
        let raw = muxer.finish().unwrap();

        let parsed = demux(&raw).unwrap();
        assert_eq!(parsed.tracks.len(), 1);
        assert_eq!(parsed.packets.len(), 1);
        assert_eq!(parsed.packets[0].data, vec![0xAA; 16]);
    }

    #[test]
    fn encode_webm_roundtrip_demux() {
        let w = 16u32;
        let h = 16u32;
        let y_len = (w * h) as usize;
        let uv_len = ((w / 2) * (h / 2)) as usize;
        let frame_len = y_len + uv_len * 2;
        let mut raw = vec![0u8; frame_len * 2];
        for i in 0..y_len {
            raw[i] = (i as u8).wrapping_mul(3);
            raw[frame_len + i] = (i as u8).wrapping_mul(5);
        }
        for i in 0..uv_len {
            raw[y_len + i] = 128;
            raw[y_len + uv_len + i] = 128;
            raw[frame_len + y_len + i] = 120;
            raw[frame_len + y_len + uv_len + i] = 136;
        }

        let webm = encode_webm_bytes(&raw, w, h, 30).unwrap();
        let parsed = demux(&webm).unwrap();
        assert_eq!(parsed.header.doc_type, DocType::WebM);
        assert_eq!(parsed.tracks.len(), 1);
        assert_eq!(parsed.tracks[0].codec_id, "V_VP9");
        assert_eq!(parsed.packets.len(), 2);
        assert!(parsed.packets.iter().all(|p| p.is_keyframe));
    }

    #[test]
    fn encode_webm_alpha_roundtrip_demux() {
        let w = 16u32;
        let h = 16u32;
        let frame_len = (w * h * 4) as usize;
        let mut raw = vec![0u8; frame_len * 2];
        for f in 0..2usize {
            for r in 0..h as usize {
                for c in 0..w as usize {
                    let i = f * frame_len + (r * w as usize + c) * 4;
                    if c < 8 {
                        raw[i] = 220;
                        raw[i + 1] = 60;
                        raw[i + 2] = 40;
                        raw[i + 3] = 255;
                    } else {
                        raw[i + 3] = 0;
                    }
                }
            }
        }
        let webm = encode_webm_alpha_bytes(&raw, w, h, 30, 64, None, 60).unwrap();
        let parsed = demux(&webm).unwrap();
        assert_eq!(parsed.header.doc_type, DocType::WebM);
        assert_eq!(parsed.tracks.len(), 1);
        assert_eq!(parsed.tracks[0].codec_id, "V_VP9");
        assert_eq!(parsed.packets.len(), 2);
    }

    #[cfg(feature = "h264")]
    #[test]
    fn encode_h264_cavlc_and_ipcm() {
        let w = 16u32;
        let h = 16u32;
        let y_len = (w * h) as usize;
        let uv_len = ((w / 2) * (h / 2)) as usize;
        let frame_len = y_len + uv_len * 2;
        let mut raw = vec![128u8; frame_len * 2];
        for y in 0..h as usize {
            for x in 0..w as usize {
                raw[y * w as usize + x] = ((x * 16 + y * 4) % 256) as u8;
            }
        }

        let cavlc =
            encode_h264_bytes(&raw, w, h, 28, false, true, 60, H264Preset::Balanced).unwrap();
        assert!(cavlc.starts_with(&[0, 0, 0, 1]));
        let inter =
            encode_h264_bytes(&raw, w, h, 28, false, false, 60, H264Preset::Balanced).unwrap();
        assert!(inter.starts_with(&[0, 0, 0, 1]));
        let ipcm =
            encode_h264_bytes(&raw, w, h, 0, false, false, 60, H264Preset::Balanced).unwrap();
        assert!(ipcm.starts_with(&[0, 0, 0, 1]));
        let lossless =
            encode_h264_bytes(&raw, w, h, 28, true, false, 60, H264Preset::Balanced).unwrap();
        assert_eq!(ipcm, lossless);
    }

    #[cfg(not(feature = "h264"))]
    #[test]
    fn encode_h264_disabled_without_feature() {
        let err = cmd_encode_h264(&[]).unwrap_err();
        assert!(err.contains("--features h264"), "unexpected error: {err}");
    }

    #[test]
    fn parse_mem_available_bytes_works() {
        let sample = "MemTotal:        8192000 kB\nMemFree:         2048000 kB\nMemAvailable:    6144000 kB\n";
        assert_eq!(parse_mem_available_bytes(sample), Some(6144000 * 1024));
        assert_eq!(parse_mem_available_bytes("MemTotal: 1024 kB\n"), None);
    }
}
