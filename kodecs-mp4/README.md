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

The internal cursor follows fixed container paths. Unknown boxes are skipped
without copying. Sample tables are validated by extent and read one row at a
time. No input count controls an allocation. This version has no public writer.

Rattle proves termination and panic freedom of the native MIR. Tests exercise
the generated Rust and its safe adapters separately. Git builds use the
workspace Nix shell and snek. Packaged builds use plain Cargo.

Field layouts and test fixtures are adapted from
[mp4-atom v0.18.0](https://github.com/kixelated/mp4-atom/tree/v0.18.0),
copyright 2024 Luke Curley, under MIT OR Apache-2.0. Both license texts are
included in this package.
