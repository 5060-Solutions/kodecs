# AAC decoder checks

Run from the workspace root in the Nix development shell. The harness is
internal. The packaged decoder has no dependencies.

```sh
just test kodecs-aac kodecs-aac-harness
bash kodecs-aac-harness/parity.sh
bash kodecs-aac-harness/vectors.sh
swole sim --report .tmp/alloc.json -- -p kodecs-aac-harness --bench decode
```

The parity example compiles the Rattle case drivers as Rust and checks their
answers against the recorded interpreter results, including PCM and overlap.
It runs the baseline and AVX2 paths on capable x86-64 hosts and NEON on
AArch64. The script also runs scalar and SIMD WebAssembly with Node.
For ASan, use the nightly shell on Linux.

```sh
nix develop .#nightly --command env RUSTFLAGS=-Zsanitizer=address cargo test \
    -p kodecs-aac-harness --example parity --target x86_64-unknown-linux-gnu
```

The conformance script downloads hash-pinned ISO/IEC 14496-26 vectors and
reference PCM from the FATE suite. It checks each in-scope stream against
FFmpeg at the full-accuracy limits and checks the peak error against the
quantized 16-bit references. It also compares every channel to direct
`f64` synthesis from the reconstructed spectral lines. The standard leaves the
random sequence of PNS open, so for `al18_44`, which is all noise, the forward
MDCT takes both references back to spectral lines and the level of each
scalefactor band must meet the same limits. The PCE of `al07_96` declares
a coupling channel and must be rejected. The script also generates 96 kHz
5.1 and 7.1 streams with different test tones on each channel.

To regenerate the small stereo fixture used by replay and allocation tests,
run the following command with FFmpeg 9.0.3.

```sh
ffmpeg -f lavfi -i 'aevalsrc=0.1*sin(2*PI*723*t)|0.2*sin(2*PI*1904*t):s=44100:d=0.08' \
    -c:a aac -aac_pns 0 -f adts kodecs-aac/tests/data/tones.aac
```
