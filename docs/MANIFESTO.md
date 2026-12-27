# The FF-Theseus Manifesto

For 25 years, FFmpeg has been the quiet spine of digital media. From satellite uplinks to browser playback, from cinema restoration to pocket cameras, its C codebase has carried the weight of every format the world invented.

We do not throw away a ship that crossed every ocean. We replace it the way shipwrights have always replaced vessels built to last: **one plank at a time**.

## Principles

1. **Exact ABI compatibility first.** A drop-in plank must speak the exact `SONAME` and C ABI contract that FFmpeg already links against. Zero patches to `/usr/bin/ffmpeg`.
2. **Zero flag days.** Users keep every `-vf`, `-af`, `-lavfi`, `-c:a`, `-c:v`, and `-f` flag they have memorized for decades.
3. **Eliminate runtime sprawl.** Each pure-Rust plank sheds legacy C/C++/OpenMP/TLS/font-shaping dependencies: `libstdc++.so.6`, `libgomp.so.1`, `libz.so.1`, `libfftw3`, `libvulkan`, `liblcms2`, OpenSSL/GnuTLS, mbedtls, FreeType, HarfBuzz, FriBidi, and Fontconfig.
4. **Honest measurement.** Every plank is tracked against the 80-component FFmpeg architecture map. No vague claims, only verifiable `.so` paths, SONAME locks, and differential tests.
5. **Respect the craft.** When the last C plank is swapped out, the vessel still sails as `ffmpeg`, faster to audit, safer in memory, and built for the next 25 years.
