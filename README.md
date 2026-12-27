# FF-Theseus (`ffths`)

**FF-Theseus** is the incremental `LD_PRELOAD` orchestrator and Ship of Theseus hull auditor for FFmpeg (map node: `cli-ffmpeg`).

Instead of rewriting FFmpeg in a single flag day, FF-Theseus honors 25 years of FFmpeg history by replacing individual C libraries one plank at a time with pure-Rust drop-in shared libraries carrying exact SONAME compatibility.

- **Zero external dependencies:** `std` only across `ffths-core`, `ffths`, `ffths-diff-test`, and `ffths-web`.
- **Memory safe:** `#![forbid(unsafe_code)]` enforced in `ffths-core` and `ffths`.
- **Full 31-plank registry:** Tracks all 31 shipped NVM Rust planks against the 80-component FFmpeg architecture map.
- **Quote-aware & hardened audit parser:** Zero-allocation ASCII matching prevents substring false positives (`pass`/`class` vs `ass`, `insert`/`assert` vs `srt`, `resampler=swr` vs `soxr`).
- **Live `LD_PRELOAD` verified:** Tested via `ffths exec` against real `/usr/bin/ffmpeg` with built Rust `.so` planks (`rnnoisers` / `libbs2b.so.0`, `lamers` / `libmp3lame.so.0`).
- **Interactive WASM Hull Visualizer:** Obsidian UI at `web/index.html` powered by `web/ffths_web.wasm`, with status legend (green = Rust, blue = C, orange glow = matched FFmpeg command).

## CLI Usage

```bash
# Audit all 31 planks, active .so status, eliminated C deps, and Theseus Score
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

## License

Dual-licensed under `MIT OR Apache-2.0`.
