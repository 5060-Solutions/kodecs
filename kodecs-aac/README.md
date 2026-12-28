# kodecs-aac

AAC-LC decoding for native Rust and `wasm32-unknown-unknown`, including
`+simd128`. The decoder accepts MPEG-4 raw access units or complete MPEG-2
and MPEG-4 ADTS frames. It recognizes `mp4a.40.2`, `mp4a.40.02` and `mp4a.67`.
This crate is under evaluation and has no crates.io release yet.

```rust
use kodecs_aac::Decoder;

fn play(asc: &[u8], access_units: &[&[u8]]) -> Result<(), kodecs_aac::Error> {
    let mut decoder = Decoder::new(asc)?;
    let config = decoder.config();
    let channels = usize::from(config.channels);
    let mut pcm = vec![0.0; decoder.frame_len() * channels];
    for unit in access_units {
        let written = decoder.decode_interleaved(unit, &mut pcm)?;
        let audio = &pcm[..written * channels];
        // Play audio at config.rate Hz.
        assert_eq!(audio.len(), pcm.len());
    }
    Ok(())
}
# play(&[0x12, 0x08], &[&[0, 0, 0, 7]])?;
# Ok::<(), kodecs_aac::Error>(())
```

For ADTS, call `Decoder::from_adts` with the first frame and pass it again
to decode. `parse_adts` reads the frame length from a stream prefix.
A zero channel configuration requires a leading program configuration element
(PCE) in the first frame. `packet_len` includes all one to four blocks.
CRC fields are skipped and block positions are checked. CRC values are not
verified.

The output is unclipped `f32` PCM at unit full scale in MPEG element order,
which is not the order of WAVE or FFmpeg. By channel configuration:

| Configuration | Channels |
| --- | --- |
| 1 | center |
| 2 | left, right |
| 3 (3.0) | center, left, right |
| 4 (4.0) | center, left, right, back center |
| 5 (5.0) | center, left, right, left surround, right surround |
| 6 (5.1) | center, left, right, left surround, right surround, LFE |
| 7 (7.1 front) | center, left center, right center, left, right, left surround, right surround, LFE |
| 11 (6.1) | center, left, right, left surround, right surround, back center, LFE |
| 12 (7.1) | center, left, right, left side, right side, left back, right back, LFE |

A PCE lists its elements in the order front, side, back, LFE, and a frame
matches them by element type and tag. For planar output, pass one
mutable slice per channel to `decode_planar`. Both methods return samples
per channel and allocate nothing during decode. A rejected packet leaves
the output and decoder history untouched.

## Scope

The core supports 1024 samples per block, long and eight-short windows, and
one to eight channels. A different rate or layout needs a new decoder.
Coupling, prediction, 960-sample frames and other core object types are
unsupported.

The constructor reads SBR and PS signalling, including the short GPAC
extension. It fixes the rate and channel count before decoding. A core of
24 kHz or below with implicit SBR permission uses twice its rate. A mono
core with implicit PS permission produces two identical channels on LC
blocks. Explicit SBR or an SBR fill payload returns `Error::Unsupported`
at decode until HE-AAC synthesis is available.

## Verification and licensing

The native Rattle core has `#![total]` and `#![never_panics]` and contains no
unsafe code. The proof checks bounds, integer overflow and termination of
the Rattle MIR with 64-bit `core` and `alloc`. The AAC crate checks `usize`
bounds for both 32 and 64 bits. The generated mir2rs runtime uses checked
operations on 32-bit targets including WebAssembly and unchecked operations
on 64-bit targets. The proof does not cover the translation, rustc, Rust
shell, or audio accuracy. The handwritten shell forbids unsafe code.

In a Git checkout, run `just rattle-check` in the workspace dev shell before
building. `just rattle-package` checks an unpacked archive with the generated
Rust included, offline with plain Cargo and no snek. The workspace AAC
harness replays interpreter results and checks the transforms against
direct `f64` sums and full streams against ISO/IEC 14496-26 tolerances
and FFmpeg 9.0.

MIT AND BSD-3-Clause. `src/bits.rt` derives from BSD-3-Clause ChromiumOS
code (LICENSE-rbsp). The rest is MIT, adapted from the AAC bitstream and DSP programs in
[kixel-ai/rattle2](https://github.com/kixel-ai/rattle2/commit/1709c117fae31a8f712789c4afc199338a66ea87).
The spectral, scalefactor, window-band and QMF tables use ISO/IEC 14496-3
values via oxideav-aac 0.2.0 (MIT). LICENSE has both copyright notices. The
`books.py` and `tables.py` scripts reproduce the large lookup tables.
