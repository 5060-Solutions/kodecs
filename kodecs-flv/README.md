# kodecs-flv

Read and write FLV v1 files or bare FLV tag bodies without doing I/O. An RTMP
receiver can parse an audio or video message directly. Configuration records
such as av1C and sample bytes stay borrowed and unchanged.

```rust
use kodecs_flv::{Header, Packet, Tag, Tracks};

let body = b"\x90av01\x81\x00\x0c\x00";
let tracks = Tracks::parse(true, body)?;
let media = tracks.header();
assert_eq!(media.packet, Packet::SequenceStart);
assert_eq!(tracks.clone().next().unwrap().payload, &body[5..]);
let encoded = media.encode(tracks)?;

let mut file = Vec::new();
Header { audio: false, video: true, extension: &[] }.write(&mut file)?;
Tag { kind: 9, timestamp: 42, body: &encoded }.write(&mut file)?;
let mut input = file.as_slice();
assert!(Header::read(&mut input)?.video);
assert_eq!(Tag::read(&mut input)?.body, body);
assert!(input.is_empty());
# Ok::<(), kodecs_flv::Error>(())
```

For chunked input, read one header and then one tag at a time. On `Error::Short`,
retain the unread suffix and append more bytes. At EOF the header must have
been read and the suffix must be empty. Errors leave the cursor unchanged.
The file reader checks reserved bits, the zero stream ID, the initial zero
previous size and every tag trailer. It accepts data offsets through 64 KiB,
matching the original importer. The 24-bit size limit applies to each body.

File framing treats bodies as opaque. Use `Tracks::parse(false, body)` for
audio and `Tracks::parse(true, body)` for video. Supported layouts include
legacy AAC, MP3 and AVC and Enhanced RTMP single and multitrack packets.
Unknown enhanced FourCCs are preserved. The codec layer decides how to handle
them. Unsupported legacy codecs and ModEx packets return errors. All tracks
are checked before iteration. Signed composition times are separate from
sample bytes in AVC, HEVC and VVC packets. The frame type of a Metadata packet
is preserved but not checked, since E-RTMP v2 tells receivers to ignore it.

`Script` covers the FLV AMF0 event-name/value form and the RTMP
`@setDataFrame` wrapper around `onMetaData`. It checks value structure to a
depth of 16 containers and leaves field interpretation to the caller. Use a
general AMF0 decoder for RTMP data messages with several arguments, such as
`|RtmpSampleAccess`.

## Verification

Rattle proves termination and absence of panics for the native MIR of
`src/file.rt`, `src/media.rt` and `src/script.rt`. The proof excludes the
translation to Rust, generated runtime, safe slice and allocation adapters
and wire compatibility. Tests and fuzz targets check those separately.
Git builds emit Rust from the recorded MIR. The packaged crate includes the
generated source and builds offline with plain Cargo.
