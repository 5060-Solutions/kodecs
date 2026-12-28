# kodecs-srt

Sans-io [SRT](https://github.com/Haivision/srt) (Secure Reliable Transport) in live mode, in pure Rust: the HSv5 caller and listener handshakes, stream IDs, AES encryption under a passphrase, negotiated TSBPD latency, ACK/NAK retransmission, too-late packet drop, and statistics.

To call a listener, drive a `Connection`: it dials, carries media, and closes. To accept callers, drive a `Listener`, which hands out a `Connection` for each.
Neither touches a socket or a clock. Pass them each datagram your UDP socket receives, send the ones `poll_transmit` returns, and wake them when `poll_timeout` says. Give every call the time since one fixed monotonic origin as an `Instant`.
The [crate docs](https://docs.rs/kodecs-srt) show a whole driver for each.

The [migration guide](MIGRATE.md) covers API changes for drivers.

A fork of [srt-protocol](https://crates.io/crates/srt-protocol) 0.4.4 from [srt-rs](https://github.com/rosalyntg/srt-rs), with rendezvous and file mode deleted.
The crate docs describe how the fork handles malformed packets and bounds work and buffering.
[moq-srt](https://crates.io/crates/moq-srt) uses it to bridge SRT to Media over QUIC.

Licensed under [Apache-2.0](LICENSE), as the upstream crate is.

## Implementation and verification

The native Rattle core handles packet framing, loss lists, sequence and message
numbers, microsecond clocks, option bounds and HSv5 negotiation. Rattle proves
termination and absence of panics on its MIR. Contracts cover modular arithmetic,
the 512-byte stream ID limit and progress through NAKs. Each step consumes one
or two words and returns endpoints, even for a range spanning a billion packets.

Rust owns the driver API, packet buffers, addresses, clocks, randomness, keyed
listener cookies and RustCrypto operations. Tests exercise the generated Rust
and its runtime, the handwritten adapters and interoperability with libsrt.
These layers are outside the MIR proof.

Git builds use the workspace's pinned snek toolchain. Published archives contain
the generated Rust and build offline with Cargo once dependencies are cached.
