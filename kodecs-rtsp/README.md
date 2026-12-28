# kodecs-rtsp

`kodecs-rtsp` is a bounded, networking-agnostic RTSP 1.0 client. Drive
`DESCRIBE`, TCP-interleaved `SETUP`, `PLAY`, keepalive, and `TEARDOWN` with
caller-owned bytes and time. Reads can split anywhere, including between an
interleaved `$` frame and an RTSP response. A frame that a camera writes into
the middle of a response head is recognized by its negotiated channel, while a
response body is opaque for its whole `Content-Length`. The session never opens
a socket, follows a redirect, or sends credentials to a host selected by SDP.

The session SDP parser extracts H.264, H.265, MPEG-4 AAC, and Opus parameters.
Each stream uses its first supported payload type. Media with no supported one,
or without the parameters it needs, stays visible in [`Stream`] so a caller can
report it, and never fails the other streams.

The client supports Basic and RFC 7616 Digest authentication, including MD5,
SHA-256, qop=auth, and RFC 2617's no-qop form. It retries a stale Digest nonce
once. On `OPTIONS` and `TEARDOWN`, a new nonce can trigger that retry even
when the camera omits `stale=true`.

Any Digest offer rules out Basic, even if the client cannot use the offered
algorithm or qop. An attacker on the path could still offer only Basic, so
provide a TLS connection on untrusted networks. The driver requires `rtsp://`
for the request URL and absolute SDP controls. It does not support `rtsps://`.

`Credentials` and typed protocol errors redact secrets in `Debug`, and URLs in
events print only their scheme and authority. Transmitted request bytes are plain `Bytes`,
and callers must avoid logging them because they can contain an `Authorization`
header.

The native Rattle modules in `src/wire.rt`, `src/auth.rt`, `src/sdp.rt`, and
`src/session.rt` are proven to terminate and never panic on host, ASan, Wasm, and
ARMv7 targets. Protocol behavior and resource limits are tested, not proven, and
hashing, Base64, allocation, and the safe API shell remain Rust. Peer-controlled
headers, body lengths, stream count, parameter sets, and staging bytes all have explicit
limits. `mir/` records are checked in so the packed crate materializes generated
Rust and builds offline without `snek`.
