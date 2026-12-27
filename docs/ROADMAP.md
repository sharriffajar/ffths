# FF-Theseus Roadmap

## Completed (31 / 80 FFmpeg Map Components)

- **Drop-In SONAME Planks (`LD_PRELOAD`):** `subrs` (`libass.so.9`), `vmafrs` (`libvmaf.so.3`), `soxrrs` (`libsoxr.so.0`), `zimgrs` (`libzimg.so.2`), `vidstabrs` (`libvidstab.so.1.1`), `rubberbandrs` (`librubberband.so.2`), `chromaprintrs` (`libchromaprint.so.1`), `mysofars` (`libmysofa.so.1`), `rnnoisers` (`libbs2b.so.0`), `lamers` (`libmp3lame.so.0`), `aribrs` (`libzvbi.so.0`), `srtrs` (`libsrt.so.1.5`), `ristrs` (`librist.so.4`), `placebors` (`libplacebo.so.338`), `opticalrs` (`libbluray.so.2`).
- **Native Rust Engine Planks:** `bitmapsbrs`, `deintrs`, `denoisers`, `optflowrs`, `mezzaniners`, `mezzdecrs`, `filterdagrs`, `mxfrs`, `surroundrs`, `aacrs`, `pixfmtrs`, `speechrs`, `vorbisac3rs`, `hwaccelrs`, `rustren`, `cef-rs`.
- **Phase 2 & 3 Hardening:** Live `ffths exec` verification against `/usr/bin/ffmpeg` (`rnnoisers`, `lamers`, exit-code forwarding), quote-aware `-filter_complex` parsing, false-positive trap tests, zero-allocation ASCII matching optimizations, **10,000-case fuzz sweep (0 panics)**, and interactive legend polish in `web/index.html`.

## Next Milestones

1. Unified staging script to collect all built drop-in `.so` symlinks into `/root/ffths/dist`.
2. Automated `DT_NEEDED` delta reports comparing system `.so` files against pure-Rust replacements.
3. Remaining 49 FFmpeg map components: core container demuxers/muxers, remaining audio/video codecs, and pure-Rust CLI frontend replacement.
