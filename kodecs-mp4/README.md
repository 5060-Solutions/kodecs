# kodecs-mp4

Borrowed, sans-I/O inspection of ISO base media files and fragmented MP4.
Pass complete boxes to `Init::parse` or `Fragment::parse`. Parsing checks
the outer framing and header. Iterate `tracks()` and each track’s `entries()`
to check their fields. Errors are returned at the level being inspected.

```rust
use kodecs_mp4::{Init, Result};

fn inspect(bytes: &[u8]) -> Result<()> {
    for track in Init::parse(bytes)?.tracks() {
        let track = track?;
        for entry in track.entries() {
            let entry = entry?;
            println!("{} uses {}", track.id, entry.kind);
            // entry.config borrows the original codec configuration.
        }
    }
    Ok(())
}
```

`mp4::Index` lists where every audio and video sample of a plain or fragmented
file lies, and when it decodes and presents after the track's edit list.
`Index::parse` takes a file in memory. `mp4::Indexer` asks for one byte range at
a time, only for box headers and metadata, so a large or remote file is never
read whole:

```rust
use kodecs_mp4::{Result, mp4::Index};

fn first_keyframe_after(file: &[u8], seconds: u64) -> Result<Option<u64>> {
    let index = Index::parse(file)?;
    let Some(track) = index.tracks.first() else { return Ok(None) };
    let start = seconds * u64::from(track.timescale);
    let mut samples = track.samples.iter();
    Ok(samples.find(|it| it.keyframe && it.pts >= start).map(|it| it.offset))
}
```

The internal cursor follows fixed container paths. Unknown boxes are skipped
without copying. Sample tables are validated by extent and read one row at a
time. No input count controls an allocation: an index holds at most one sample
per byte of the file, each inside an `mdat`. This version has no public writer.

Rattle proves termination and panic freedom of the native MIR, and the bound on
an index's samples. Tests exercise the generated Rust and its safe adapters
separately, and compare indexes with moq-mux's and with a simpler model. Git
builds use the workspace Nix shell and snek. Packaged builds use plain Cargo.

Field layouts and test fixtures are adapted from
[mp4-atom v0.18.0](https://github.com/kixelated/mp4-atom/tree/v0.18.0),
copyright 2024 Luke Curley, under MIT OR Apache-2.0. Both license texts are
included in this package. `faststart.mp4`, `bframes.mp4` and `hybrid.mp4` come
from [moq-mux](https://github.com/moq-dev/moq/tree/3e41ecec56/rs/moq-mux) under
the same licenses.
