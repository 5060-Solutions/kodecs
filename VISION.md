# Vision

Bury the legacy C media stack—FFmpeg, OpenH264, x264, libopus, Emscripten
polyfills, and C-header FFI builds—with one MoQ-independent family of
permissively licensed crates (`kodecs-*`) built on proven Rattle cores for Rust
and WebAssembly. Beat C on safety, latency, footprint, and maintainability
without giving up speed.

## North-Star Bets

- **Delete C/FFmpeg across native and web.** Own the codecs, audio DSP,
  containers, and sans-IO protocols we rely on (`h264`, `h265`, `opus`, `aac`,
  `aec`, `mp4`, `flv`, `mpegts`, `rtmp`, `srt`, `rtsp`, native-Rattle `webrtc`)
  so native and browser apps drop FFmpeg, OpenH264, and `@moq/libav`.
- **Replace weak codecs—no patent fear.** Write or fork software codecs when
  existing ones are broken, slow, or C-encumbered (like OpenH264), never
  dodging a codec over patents. Skip rewriting solid decoders unless a safety,
  size, or WASM gap demands it.
- **Proven speed, never "safe means slow".** Write every pure core in native
  Rattle (`#![total]`, `#![never_panics]`, zero `unsafe` in `.rt`) so MIR
  proofs strip bounds checks on 64-bit targets and emit SIMD, retiring Verus
  and hand-rolled `unsafe`.
- **One proven core across native, WASM, and all hardware backends.** Compile
  one `.rt` core to crates.io Rust (`mir2rs`), kilobyte-scale zero-alloc
  `wasm32 +simd128`, and native FFI (`mir2llvm`). Own **all** hardware backends
  (VA-API, NVENC/NVDEC, V4L2, ALSA, PipeWire, Vulkan Video, VideoToolbox,
  MediaFoundation, MediaCodec) as thin zero-header FFI shells over shared
  stateless cores (bitstreams, generic `Dpb<H>`).
- **Real-time encoding, latency first.** Beat OpenH264 on conformance, speed,
  and size; close on or beat FFmpeg and x264 where architecture wins:
  macroblock-streaming H.264 decode, deterministic multi-core live encode,
  zero-alloc header parsing, and pipelined zero-copy GPU rings.
- **Default-on hardware and misuse-proof APIs.** Runtime loading (`dlopen`,
  ioctls, OS frameworks) keeps hardware default-on with zero C headers. Break
  fork APIs to make misuse impossible, and expose shared primitives (`Dpb<H>`)
  publicly—if it feels wrong to expose, fix it.

## Anti-Goals

- **No B-frame or VOD encoding.** Real-time encoding only—no B-frame encoding,
  lookahead/mb-tree, or offline VOD encoder modes (container recording/indexing
  like `kodecs-mp4` stays in scope).
- **No speculative umbrella crates.** Reject wrapper crates (`kodecs-media`,
  `kodecs-dlopen`, tiny parser crates) unless they delete real duplication.
- **No neural/ML bloat.** Skip Opus DRED, Deep PLC, OSCE, LACE/NoLACE, and
  neural BWE; stay lean, deterministic, and weight-free.
- **No c2rust messes or dual-stack work.** Never ship unmaintainable C ports,
  build big features on unported pure-Rust crates ahead of Rattle, expand Verus,
  or revive Kani.
- **No wrong-target web detours.** Skip `mir2js`/`mir2wasmgc` for pixel/DSP
  loops (`wasm32 +simd128` via `mir2rs` is the target); keep JS/npm packaging
  in `moq-dev/moq`.
- **No silent guessing or vanity work.** Stay bit-exact and fail loud. Skip LoC
  targets, mutation testing, and social/launch tasks.
