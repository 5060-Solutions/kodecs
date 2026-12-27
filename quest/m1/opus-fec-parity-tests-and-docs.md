# [S] Expand Opus in-band FEC reference tests and parity docs

## Goal

Close the remaining test-matrix and minor parity/documentation gaps from
[#685](https://github.com/moq-dev/kodecs/pull/685) (`83c872ab`): match scalar
libopus 1.6.1 on SILK FEC error handling (`decoder.rs:339`), document why
`decode(&[], pcm)` retains 120 ms clamping while `decode_fec(&[], pcm)` rejects
out-of-range/unaligned slices, and add `Application::Audio`, `dtx: true`, and
single-stream short-gap multi-frame bit-exact libopus tests in
`kodecs-opus-harness/tests/fec.rs`.

Non-goals: changing multistream `decode_fec` to accept buffers smaller than the
carrier packet (`kodecs-opus/src/safe/multistream.rs:161` and
`kodecs-opus-harness/tests/fec.rs:271-276` intentionally preserve C libopus
parity), changing `set_inband_fec` to return `Result`, or starting the native
Rattle CELT/API port ([celt-and-api.md](/quest/m2/rattle-port/kodecs-opus/celt-and-api.md)).

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation and
review round 1):

- ✅ Preserve C libopus parity on multistream `decode_fec` (`BufferTooSmall`
  when `capacity < duration`, matching `multistream.rs:161` and
  `kodecs-opus-harness/tests/fec.rs:271-276`), keep strict `Err(Error::BadArg)`
  validation on `decode_fec(&[], pcm)` and infallible `()` on
  `Encoder::set_inband_fec`, and place these remaining test/doc improvements in
  `m1` so release PR [#683](https://github.com/moq-dev/kodecs/pull/683) is not
  blocked.
  - Rejected: allowing `capacity < duration` on multistream `decode_fec`
    (breaks differential fuzzing parity with C `opus_multistream_decode` at
    `kodecs-opus-harness/src/fuzz.rs:176-177`).
  - Rejected: dropping this polish quest entirely.
  - Rejected: making `decode_fec(&[])` silently clamp or making
    `set_inband_fec` return `Result<(), Error>`.

Implementation steps:

1. **Match libopus SILK FEC decode fallback and clarify docs**:
   - In `kodecs-opus/src/safe/decoder.rs:339`, change `Err(_) if range.is_none()`
     to `Err(_) if range.is_none() || fec`, matching scalar libopus 1.6.1
     (`src/opus_decoder.c:482`: `if (lost_flag)` covers both PLC `1` and FEC `2`).
   - Document in `kodecs-opus/src/safe/multistream.rs` why `decode(&[], pcm)`
     clamps `>120 ms` / truncates partial channels (existing semver contract)
     while `decode_fec(&[], pcm)` rejects them with `Error::BadArg`. (Skip
     `packet::has_lbrr` docs: `kodecs-opus/src/safe/packet.rs:28-30` already
     documents single-stream scope.)

2. **Close reference test matrix gaps**:
   - In `kodecs-opus-harness/tests/fec.rs`, add bit-exact (`Diff::exact()` +
     `final_range`) libopus 1.6.1 tests covering:
     - `Application::Audio` (with `InbandFec::On` and `InbandFec::ExceptMusic`).
     - `dtx: true` combined with in-band FEC and packet loss.
     - Single-stream multi-frame short-gap recovery (20 ms loss recovered from
       40 ms and 60 ms SILK/Hybrid carriers, plus 80/100/120 ms SILK packets,
       compared against C `opus_decode` / `opus_decode_float` or verifying
       multistream `BufferTooSmall` parity alongside single-stream recovery).

3. **Verification**:
   - Run `nix develop --command just test kodecs-opus kodecs-opus-harness` and
     `nix develop --command just ci`.
   - Attribute follow-up context to
     [#685](https://github.com/moq-dev/kodecs/pull/685) (severity `low`).

## Related

- [Port Opus CELT and top-level API cores to native Rattle](/quest/m2/rattle-port/kodecs-opus/celt-and-api.md) - preserves FEC parity and reference tests
