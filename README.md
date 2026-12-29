# FF-Theseus (`ffths`)

**FF-Theseus** is the incremental `LD_PRELOAD` orchestrator and Ship of Theseus hull auditor for FFmpeg (map node: `cli-ffmpeg`).

Instead of rewriting FFmpeg in a single flag day, FF-Theseus honors 25 years of FFmpeg history by replacing individual C libraries one plank at a time with pure-Rust drop-in shared libraries carrying exact SONAME compatibility.

- **Zero external dependencies:** `std` only across `ffths-core`, `ffths`, `ffths-diff-test`, and `ffths-web`.
- **Memory safe:** `#![forbid(unsafe_code)]` enforced in `ffths-core` and `ffths`.
- **Full 45-plank registry:** Tracks all 45 shipped NVM Rust planks against the 80-component FFmpeg architecture map (`56.25%` map coverage, `15/15` drop-in coverage, `built=43`, `source_only=2`, `missing=0`).
- **Quote-aware & hardened audit parser:** Zero-allocation ASCII matching prevents substring false positives (`pass`/`class` vs `ass`, `insert`/`assert` vs `srt`, `resampler=swr` vs `soxr`).
- **Live `LD_PRELOAD` verified:** Tested via `ffths exec` against real `/usr/bin/ffmpeg` with built Rust `.so` planks (`rnnoisers` / `libbs2b.so.0`, `lamers` / `libmp3lame.so.0`).
- **Interactive WASM Hull Visualizer:** Obsidian UI at `web/index.html` powered by `web/ffths_web.wasm`, with status legend (green = Rust, blue = C, orange glow = matched FFmpeg command).

## CLI Usage

```bash
# Audit all 45 planks, active .so status, eliminated C deps, and Theseus Score
ffths status
ffths status --json

# Print the LD_PRELOAD string for available drop-in planks
ffths preload
ffths preload --only subrs,zimgrs,vidstabrs --export

# Dry-run parse an FFmpeg command and see which Rust planks intercept it
ffths audit -i in.mp4 -vf vidstabtransform,zscale=w=1280:h=720,ass=subs.ass -af rubberband=tempo=1.1,aresample=resampler=soxr -c:a libmp3lame -f mxf out.mxf

# Execute FFmpeg with composed LD_PRELOAD (or safely preview with --dry-run)
ffths exec --dry-run -- -i in.mp4 -vf ass=subs.ass out.mp4

# Export hull state as JSON or Graphviz DOT
ffths export --json
ffths export --dot > hull.dot

# Read the manifesto
ffths manifesto
```

## Build & Verify

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p ffths
cargo build --release --target wasm32-unknown-unknown -p ffths-web
cp target/wasm32-unknown-unknown/release/ffths_web.wasm web/ffths_web.wasm
cargo run --release -p ffths-diff-test
```

## License, Trademarks & Patent Notice

### License

Dual-licensed under **MIT OR Apache-2.0**.

Both licenses are provided on an **"AS IS"** basis, without warranty of any kind. Apache-2.0 additionally includes an explicit patent license grant from contributors for their own original contributions.

### Trademark Notice

FF-Theseus (`ffths`) is an independent, clean-room open-source project and is **not** affiliated with, endorsed by, or sponsored by the FFmpeg project or any trademark holder referenced in compatibility descriptions.

Names such as **FFmpeg**, **Dolby**, **AC-3**, **E-AC-3**, **DTS**, **TrueHD**, **Blu-ray**, **Apple ProRes**, **Avid DNxHD/DNxHR**, **AcoustID**, and other referenced formats, libraries, or standards are trademarks or registered trademarks of their respective owners and are used strictly for technical identification and interoperability.

### Patent Disclaimer

This repository distributes **source code only** for educational, research, and interoperability purposes. It does not grant any third-party patent licenses.

Certain multimedia formats referenced across the broader ecosystem (including but not limited to H.264/AVC, H.265/HEVC, VVC/H.266, AAC, AC-3/E-AC-3, DTS, and TrueHD) may be covered by third-party patents in some jurisdictions. By contrast, formats such as MP3 (expired patents), AV1, Opus, Vorbis, FLAC, FFV1, UtVideo, SRT, and RIST are generally royalty-free or patent-expired. Users who compile, distribute binaries of, or deploy patent-encumbered codecs commercially are solely responsible for obtaining any required patent licenses in their jurisdiction.

### Note on Clean-Room Code Provenance

FF-Theseus and its companion pure-Rust planks are implemented independently in Rust (`#![forbid(unsafe_code)]` in core crates) for drop-in ABI interoperability. Where individual crates port or adapt permissive upstream specifications or reference tables, those origins are documented and attributed in each respective repository.
