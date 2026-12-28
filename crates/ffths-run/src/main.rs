#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use eqfftrs_core::biquad::{Biquad, BiquadTopology, FilterType};
use mkvrs_core::{demux, DocType, Muxer, MuxerConfig};
use probers_core::{format_json, probe_file};
use rematrixrs_core::{mix_interleaved_f64, ChannelLayout, RematrixMatrix, RematrixParams};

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
     ffths-run audio-dsp <input.wav> <output.wav> [--downmix stereo|mono] [--lowpass HZ]\n"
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

fn cmd_remux_mkv(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("usage: ffths-run remux-mkv <input.mkv> <output.mkv>".to_owned());
    }
    let input_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let bytes = fs::read(input_path)
        .map_err(|e| format!("failed to read '{}': {e}", input_path.display()))?;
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

    let raw = fs::read(input_path)
        .map_err(|e| format!("failed to read '{}': {e}", input_path.display()))?;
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
            for chunk in pcm.chunks_exact(2) {
                let s = i16::from_le_bytes([chunk[0], chunk[1]]);
                samples.push(s as f64 / 32768.0);
            }
        }
        WavSampleFormat::Float32 => {
            for chunk in pcm.chunks_exact(4) {
                let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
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
}
