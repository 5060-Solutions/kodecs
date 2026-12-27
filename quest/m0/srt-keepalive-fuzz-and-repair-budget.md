# [S] Fix SRT caller keepalive fuzz crash, repair budget deferral, and receiver fragment cleanup

## Goal

Fix the live `Fuzz (srt_caller)` crash on `main` (`kodecs-srt` v0.8.0) and the
two companion `kodecs-srt` regressions from [#592](https://github.com/moq-dev/kodecs/pull/592)
and [#647](https://github.com/moq-dev/kodecs/pull/647):
1. Anchor `Output`'s initial keepalive timer to connection open (`peer_last_seen`)
   rather than `socket_start_time` so handshakes taking `>= 1 s` never emit a
   spurious immediate `KeepAlive` on connect.
2. Stop RTO-deferring `lost_list` entries when `poll_transmit`'s per-call repair
   `budget` is exhausted, keeping repairs available for fresh budget and peer
   NAKs without causing a 10 µs timer spin at `budget == 0`, and eliminate the
   `Instant::MAX` infinite loops.
3. Run `discard_abandoned_prefix()` on arrival in `ReceiveBuffer::push_packet`
   when `too_late_packet_drop == false` so malformed orphan fragments neither
   suppress playout wakeups nor exhaust buffer capacity before `poll_recv()`.

Non-goals: changing the public `Connection::poll_transmit` signature or wire
format, replacing `seed: [u8; 32]`, or starting the native Rattle ARQ/engine
port ([arq-tsbpd-and-engine.md](/quest/m2/rattle-port/kodecs-srt/arq-tsbpd-and-engine.md)).

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation):

- ✅ On repair `budget` exhaustion in `SendBuffer::transmit`, stop selecting
  repairs for the current poll without mutating `lost_list` or inserting
  full-RTO entries into `deferred`, keeping `lost_list` intact for refilled
  budgets and peer NAKs while preserving `#592`'s constraints that fresh media
  still sends and `budget == 0` never triggers a 10 µs timer spin.
  - Rejected: deferring over-budget repairs for a shorter pacing interval
    (still couples a per-call byte cap to synthetic delay state).
  - Rejected: keeping full-RTO deferral semantics and only fixing
    `Instant::MAX` (starves repairs past 120 ms TSBPD latency and silently
    drops peer NAKs whenever a token-bucket driver hits `budget == 0` mid-batch).

Implementation steps:

1. **Fix live `Fuzz (srt_caller)` crash (`Output::new` keepalive anchor)**:
   - In `kodecs-srt/src/protocol/output/mod.rs:39`, initialize `keepalive` with
     `Timer::new(settings.peer_last_seen, KEEPALIVE)` (matching `Timers::new`
     at `kodecs-srt/src/connection/engine/mod.rs:138`) instead of
     `settings.socket_start_time`. When a caller's Conclusion takes `1.0–3.0 s`
     (within `TIMEOUT`), anchoring to `socket_start_time` made `keepalive`
     expire before the connection opened, so `#592`'s `write_packet` keepalive
     check (`engine/mod.rs:248-250`) emitted a spurious `KeepAlive` immediately
     on connect and panicked `kodecs-srt/src/fuzz.rs:481` (`concluded twice`).
   - Check `Caller::step` (`kodecs-srt/src/fuzz.rs:479-504`) so event transitions
     and handshake transmits stay cleanly ordered, and add a unit/fuzz
     regression test replaying a `>= 1.1 s` induction-to-conclusion gap (including
     the `crash-c5b39d707b7e6c1be10a9ac51c556fc921601ec0` reproducer from run
     [52127082874](https://github.com/moq-dev/kodecs/actions/runs/52127082874)).

2. **Fix `SendBuffer::transmit` repair budget handling and `Instant::MAX` spins**:
   - In `kodecs-srt/src/protocol/sender/buffer.rs:405-443`, when a repair's
     payload exceeds the remaining `budget`, stop selecting repairs for the
     current `poll_transmit` call and fall through to fresh media instead of
     popping the remaining `lost_list` into `deferred` for a full RTO. Keep
     `lost_list` intact so the next poll with refilled budget and incoming peer
     NAKs (`buffer.rs:386-389`) are honored immediately.
   - **Preserve pacing backlog cap (`#448`)**: Repairs withheld by `budget`
     *must* be excluded from `SendBuffer::ready()` (`buffer.rs:142-144`) and
     `Timers`'s catch-up backlog (`Timers::advance_snd` / `trim_snd`), so a
     burst of peer NAKs while `budget == 0` cannot earn catch-up credit that
     lets fresh media burst past `Timers::BURST` (6) on a later turn. Update
     `deferred_repairs_leave_no_backlog_credit_for_fresh_media`
     (`kodecs-srt/src/connection/engine/test.rs:1048`) to keep `budget == 0` on
     both polls (preserving the `Timers::BURST` cap on fresh media), and add a
     companion test verifying that refilling `budget > 0` on the next poll
     immediately transmits the waiting repairs and honors new peer NAKs.
   - Update `Connection::poll_transmit` docs (`kodecs-srt/src/connection/mod.rs:311`)
     and `Timers` / `Engine::next_timer` so a caller polling with `budget == 0`
     does not spin on a 10 µs send timer when only over-budget repairs wait.
   - Guard saturating timer re-insertion at `Instant::MAX` in both
     `SendBuffer::transmit` (`buffer.rs:433`) and `Listener::handle_timeout`
     (`kodecs-srt/src/listener/mod.rs:413-419` / `listener/session.rs:31-41`)
     so `now` near `Instant::MAX` cannot spin forever.
   - Fix `SenderContext::handle_ack_packet` (`kodecs-srt/src/protocol/sender/mod.rs:188-196`)
     to call `self.timers.trim_snd(self.sender.ready())` *after*
     `apply_credit(...)`.

3. **Fix `ReceiveBuffer::push_packet` malformed-fragment cleanup (`#647` gap)**:
   - In `kodecs-srt/src/protocol/receiver/buffer.rs:246`, change
     `if self.discarding_fragments` to
     `if self.discarding_fragments || !self.too_late_packet_drop` so malformed
     orphan fragments are discarded on arrival even before `poll_recv()` runs.
   - Add regression tests verifying (a) `poll_timeout()` returns the valid next
     message's playout deadline after an orphan fragment with
     `too_late_packet_drop = false` before `poll_recv()` is called, and (b) a
     batch of `max_buffer_size` malformed orphan packets does not trigger
     `BufferFull` for valid subsequent packets.

4. **Verification**:
   - Run `nix develop --command just ci`, `just fuzz srt_caller` / `srt_connection`
     seed and crash-input replay, and `just interop` (libsrt loopback with loss
     and encryption).
   - Attribute culprits with `quest pr caused-by`:
     [#592](https://github.com/moq-dev/kodecs/pull/592) (keepalive anchor +
     repair budget deferral, severity `high`) and
     [#647](https://github.com/moq-dev/kodecs/pull/647) (`push_packet` fragment
     cleanup guard, severity `high`).

## Closes

- [#699](https://github.com/moq-dev/kodecs/issues/699)
- [#700](https://github.com/moq-dev/kodecs/issues/700)

## Related

- [Port kodecs-srt ARQ, TSBPD, and connection engine](/quest/m2/rattle-port/kodecs-srt/arq-tsbpd-and-engine.md) - must preserve these keepalive, budget, and fragment-cleanup fixes when porting to native Rattle
