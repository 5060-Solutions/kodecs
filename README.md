# kodecs

Rust codecs, media protocols and Linux device APIs. Each crate works independently of [MoQ](https://github.com/moq-dev/moq).

- **H.264** — clean-room Rust under MIT or Apache-2.0. Decode as fragments of a NAL unit arrive, down to the last complete macroblock. Rattle proves the decoded picture buffer, the CABAC engine's register transitions, and the motion compensation kernels. Verus proves parser bounds. The decoder matches [99/99 in-scope ITU-T H.264.1 streams](kodecs-h264-harness/tests/conformance.rs) bit for bit. In the same harness, OpenH264 [fails 43 streams](kodecs-h264-reference/tests/conformance.rs) and differs from FFmpeg on [9 of 10 High-profile 1080p captures](kodecs-h264-reference/tests/clips.rs).
- **Opus** — a port of scalar libopus 1.6.1, all of it in Rattle, which proves that no input panics or reads out of bounds. Only the [private translation](kodecs-opus/README.md#verification-and-scope) uses `unsafe`. The decoder matches it bit for bit on [12/12 RFC 8251 vectors](kodecs-opus-harness/tests/vectors.rs).
- **Linux hardware** — build without system development headers. ALSA, PipeWire, VA-API and NVIDIA libraries load at runtime with `dlopen`. V4L2 uses kernel ioctls directly.

There is no software decoder here for AV1 (including dav1d), H.265 or VP9.
See [llms.txt](llms.txt) for API conventions and tested entry points.

## Try the codecs

In your own project, run `cargo add kodecs-h264` for video or `cargo add kodecs-opus` for audio.
Both build with Rust alone from crates.io. A checkout of this repository also needs `snek` and Python, which the Nix
dev shell has, to translate the Rattle sources. The workspace examples generate their own inputs.

```sh
nix develop --command cargo run -p kodecs-h264 --example roundtrip
nix develop --command cargo run -p kodecs-opus --example roundtrip
```

The [H.264 example](kodecs-h264/examples/roundtrip.rs) compares decoded I420 with the encoder's reconstruction.
The [Opus example](kodecs-opus/examples/roundtrip.rs) conceals two lost stereo packets and trims codec delay.

<details>
<summary>Encode and decode a single gray I420 picture</summary>

Encode and decode a single gray I420 picture with [kodecs-h264](kodecs-h264/README.md#quick-start).

```rust
use kodecs_h264::{Decoder, Encoder, PlaneRef, Yuv420, encode::Config};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = Encoder::new(Config::new(16, 16, (30, 1)))?;
    let y = PlaneRef { data: &[128; 256], stride: 16, width: 16, height: 16 };
    let c = PlaneRef { data: &[128; 64], stride: 8, width: 8, height: 8 };
    let mut out = Vec::new();
    let encoded = encoder.encode(Yuv420 { y, cb: c, cr: c }, false, &mut out)?;
    assert!(encoded.keyframe);

    let mut decoder = Decoder::new();
    let unit = decoder.decode_access_unit(&out, 0)?;
    assert_eq!(unit.lost, None);
    let picture = decoder.next_picture().unwrap();
    assert_eq!((picture.width(), picture.height()), (16, 16));
    Ok(())
}
```

</details>

<details>
<summary>Encode and decode 20 ms of stereo audio</summary>

Encode and decode 20 ms of stereo audio with [kodecs-opus](kodecs-opus/README.md#quick-start).

```rust
use kodecs_opus::{Application, Decoder, Encoder, Mapping};

fn main() -> Result<(), kodecs_opus::Error> {
    let mut encoder = Encoder::new(48_000, 2, Application::Audio)?;
    let mut decoder = Decoder::new(48_000, &Mapping::family0(2)?)?;
    let mut packet = [0; 4000];
    let len = encoder.encode(&[0; 960 * 2], &mut packet)?;
    let mut pcm = [0; 5760 * 2];
    let n = decoder.decode(&packet[..len], &mut pcm)?;
    assert_eq!(n, 960);
    let stereo = &pcm[..n * 2];
    assert_eq!(stereo.len(), 1920);
    Ok(())
}
```

</details>

## Crates

The table describes the workspace. Releases on crates.io are versioned independently and may lag behind.

| Crate | Capability | Platform | Safety and verification | License |
| --- | --- | --- | --- | --- |
| [kodecs-aac](kodecs-aac) [↗](https://crates.io/crates/kodecs-aac "crates.io") | Decode AAC-LC and HE-AAC v1/v2, raw and ADTS, and encode raw AAC-LC, mono to 7.1 | Rust and WebAssembly | Rattle MIR proofs, reference and conformance tests | MIT and BSD-3-Clause |
| [kodecs-aec](kodecs-aec) [↗](https://crates.io/crates/kodecs-aec "crates.io") | Cancel echo, suppress noise, level speech and limit peaks in 10 ms frames, 16 to 48 kHz | Rust and WebAssembly | Rattle MIR proofs, synthetic room tests, fuzz replay | BSD-3-Clause |
| [kodecs-h264](kodecs-h264) [↗](https://crates.io/crates/kodecs-h264 "crates.io") | Parse and write AVC, decode progressive 8-bit 4:2:0 through High, encode Constrained Baseline and Main | Rust | Rattle, Verus, conformance, SIMD vs scalar tests | MIT or Apache-2.0 |
| [kodecs-h265](rattle/kodecs_h265) [↗](https://crates.io/crates/kodecs-h265 "crates.io") | Parse HEVC parameter sets and slice headers | Rust | Proven Rattle syntax, differential fuzzing | BSD-3-Clause and MIT |
| [kodecs-opus](kodecs-opus) [↗](https://crates.io/crates/kodecs-opus "crates.io") | Encode mono/stereo, decode multistream, inspect packets | Rattle, Rust shell | Rattle-proven codec core, libopus comparisons | BSD-3-Clause |
| [kodecs-yuv](rattle/kodecs_yuv) [↗](https://crates.io/crates/kodecs-yuv "crates.io") | Convert 8-bit I420, NV12 and YUYV to and from RGB, and scale on the CPU | Rattle and Rust | Rattle MIR proofs, comparisons with `f64` equations | MIT or Apache-2.0 |
| [kodecs-flv](kodecs-flv) [↗](https://crates.io/crates/kodecs-flv "crates.io") | Read and write FLV files and bare Enhanced RTMP messages | Rattle and Rust | Proven MIR, wire round trips | MIT or Apache-2.0 |
| [kodecs-mp4](kodecs-mp4) [↗](https://crates.io/crates/kodecs-mp4 "crates.io") | Stream fMP4/CMAF and index, record or repair MP4 files | Rattle and Rust | Proven MIR, wire fixtures and fuzz replay | MIT or Apache-2.0 |
| [kodecs-mpegts](kodecs-mpegts) [↗](https://crates.io/crates/kodecs-mpegts "crates.io") | Demux, packetize, recover clocks and schedule transport streams | Rattle and Rust | Rattle MIR proofs, property tests and fuzz replay | MIT or Apache-2.0 |
| [kodecs-rtmp](kodecs-rtmp) [↗](https://crates.io/crates/kodecs-rtmp "crates.io") | Serve, dial, publish and play RTMP | Rust | Bounded parsing, model tests, FFmpeg interop | MIT |
| [kodecs-rtsp](kodecs-rtsp) [↗](https://crates.io/crates/kodecs-rtsp "crates.io") | Sans-IO RTSP 1.0 client, RTP depacketizers and RTCP sender reports | Rattle, Rust | MIR proof, redacted errors, fuzz targets | MIT or Apache-2.0 |
| [kodecs-srt](kodecs-srt) [↗](https://crates.io/crates/kodecs-srt "crates.io") | SRT live mode, handshakes, timed delivery and retransmission | Rust | Rattle-proven protocol core, model tests, libsrt interop | Apache-2.0 |
| [kodecs-alsa](kodecs-alsa) [↗](https://crates.io/crates/kodecs-alsa "crates.io") | Stream PCM and enumerate devices | Linux | Miri and null PCM tests | MIT or Apache-2.0 |
| [kodecs-pipewire](kodecs-pipewire) [↗](https://crates.io/crates/kodecs-pipewire "crates.io") | Stream media, inspect the registry and handle SPA types | Linux | Miri and local daemon tests | MIT |
| [kodecs-v4l](kodecs-v4l) [↗](https://crates.io/crates/kodecs-v4l "crates.io") | Capture video and drive memory-to-memory codecs | Linux | Safe wrappers, vivid and vicodec tests | MIT |
| [kodecs-vaapi](kodecs-vaapi) [↗](https://crates.io/crates/kodecs-vaapi "crates.io") | Encode and decode AVC/HEVC, encode AV1, import DMA-BUF | Linux, Intel/AMD | Mock driver, Miri, DPB models, GPU tests | BSD-3-Clause |
| [kodecs-nvenc](kodecs-nvenc) [↗](https://crates.io/crates/kodecs-nvenc "crates.io") | Encode and decode AVC/HEVC, decode AV1 into CUDA buffers | Linux, NVIDIA | Mock driver, Miri, GPU tests | MIT |

## Browser lab

The [browser lab](demo/README.md) runs locally. Inspect H.264 or H.265 syntax, compare decoded H.264
pixels with WebCodecs, listen to Opus with simulated packet loss, or tune a live H.264 encoder.
On Linux, build the site from the workspace and open <http://127.0.0.1:8000> after starting the server.

```sh
nix develop .#demo --command just demo-build
python3 -m http.server --bind 127.0.0.1 --directory demo/dist
```

In the Nix shell, `just clippy` checks the WebAssembly target `wasm32-unknown-unknown` for
`kodecs-opus`, `kodecs-h265` (syntax only), and three `kodecs-h264` configurations. Disable default
features for syntax alone, add `decode` for the decoder, or keep the defaults to encode and decode.
The lab's [Rust bindings](demo/wasm/src/lib.rs) live in a separate Cargo workspace.

## Development

For native timing, compression quality, and binary sizes including a decode-only WASM probe, see
[`BENCHMARKS.md`](BENCHMARKS.md). The snapshot at `894d2e3f` predates H.264 screen-content search,
Main profile encoding, and the encoder's half sample cache. Regenerate it on Linux with
`nix develop --command just bench-report`.
For [browser timings, pixel comparisons and the full WASM module size](demo/README.md#browser-measurements),
run `nix develop .#demo --command just demo-test`.

Six workspace members are for testing and benchmarking only.
[`kodecs-aac-harness`](kodecs-aac-harness) checks AAC-LC and HE-AAC decoding against reference PCM, direct `f64` transforms and FFmpeg, and AAC-LC encoding against FFmpeg and quality bounds.
[`kodecs-aec-harness`](kodecs-aec-harness) checks echo cancellation, noise suppression and gain control in synthetic rooms, and measures speed and WebAssembly size.
[`kodecs-h264-harness`](kodecs-h264-harness) checks H.264 conformance and encoder reconstructions, and benchmarks kodecs-h264's decoder kernels.
[`kodecs-h264-reference`](kodecs-h264-reference) compares H.264 codecs with OpenH264, FFmpeg and x264, scores video quality with libvmaf, and checks H.265 parsing against FFmpeg.
[`kodecs-opus-harness`](kodecs-opus-harness) checks the Rust port against C libopus.
[`kodecs-rbsp-harness`](kodecs-rbsp-harness) checks SIMD start code search against the Rattle interpreter and a scalar scan.

Install [Quest](https://github.com/kixel-ai/quest/blob/main/SETUP.md) on the host and put `quest` on `PATH` before entering the Nix dev shell.
Run the following commands from the checkout to use the same tools as the merge queue.

```bash
nix develop --command just check  # lint, format, and compile checks (outside Windows, just test lints the test targets)
nix develop --command just test   # tests, and lints of test, bench, and example targets
nix develop --command just verify # Verus proofs, Linux only
nix develop --command just ci     # like the queue, check changed crates since origin/main and their dependents, reusing cached passes
nix develop --command just ci --all --no-cache --no-phases  # run the full gate as Nightly does on Linux
nix develop --command just fix    # fix what the checks can
nix develop --command just reference  # test kodecs-h264-reference on Linux, where just ci only lints it
nix develop --command just nvidia # kodecs-nvenc's NVENC and NVDEC tests on Linux
nix develop --command just v4l2   # kodecs-v4l's tests against the kernel's virtual camera and codec
nix develop --command just vaapi  # kodecs-vaapi's tests on each Intel and AMD GPU
nix develop --command just miri   # the FFI crates' offline tests under Miri, on Linux
nix develop --command just sanitize  # the FFI crates' live tests under ASan and LSan
nix develop --command just semver # every released crate against crates.io
nix develop --command just interop  # kodecs-rtmp and kodecs-srt against FFmpeg and libsrt's srt-live-transmit over loopback
```

`just v4l2` and `just sanitize` need Linux with the `vivid` and `vicodec` modules loaded as [`.github/load-vivid.sh`](.github/load-vivid.sh) does, and read-write access to their `/dev/video*` nodes; without them the V4L2 tests fail.

`just vaapi` needs Linux with an Intel or AMD render node under `/dev/dri`, and brings its own libva, drivers, and FFmpeg from nixpkgs; without a node the tests fail.

On Windows, run `just ci` from Git Bash with the MSVC Rust toolchain plus `jq`, Python, `snek`, and the tools `quest`, `just`, `cargo-shear`, and `cargo-sort` on PATH, at the versions the [Nightly workflow](.github/workflows/nightly.yml)'s `windows` job pins. It skips Verus and the reference crate. For `just fuzz`, also run `rustup toolchain install nightly` and `cargo install --locked cargo-fuzz`, and install Visual Studio's C++ AddressSanitizer component.

The repository's shared files are available under either [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT). See each crate's `Cargo.toml` for its license and the crate directory for any additional notices.
