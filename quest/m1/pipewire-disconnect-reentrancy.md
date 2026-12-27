# [S] Guard PipeWire Stream::disconnect against reentrant connect callbacks

## Goal

Prevent `kodecs-pipewire` callers from reentrantly calling `Stream::connect`
from inside `remove_buffer` or `state_changed` callbacks synchronously emitted
during `Stream::disconnect` (or `Stream::connect`'s off-main-loop cleanup path),
returning `EBUSY` cleanly instead of creating a new node mid-teardown.

Non-goals: changing `Stream`'s public method signatures or buffer-leasing model.

## Plan

Implementation steps:

1. **Add `Node::Disconnecting` guard**:
   - In `kodecs-pipewire/src/stream/mod.rs:471-481` (`Stream::disconnect`), set
     `self.node.set(Some(Node::Disconnecting))` *before* calling
     `pw_stream_disconnect`, and clear `self.node.set(None)` afterward (using a
     drop guard so panics cannot wedge the state), mirroring `StreamBox::drop`'s
     `Node::Destroying` guard (`kodecs-pipewire/src/stream/box_.rs:74`).
   - Apply the same guard to `Stream::connect`'s `!self.on_main_loop()`
     disconnect path (`kodecs-pipewire/src/stream/mod.rs:370-373`) and reject
     `Node::Disconnecting` in `Stream::connect` (`:342`) and `Stream::disconnect`
     (`:473`) with `busy()` (`EBUSY`).
   - Document the `EBUSY` behavior when `connect` is called during `disconnect`
     callbacks.

2. **Verification**:
   - Add a regression test on `libpipewire` invoking `stream.connect(...)` from
     both `remove_buffer` and `state_changed(..., Unconnected)` callbacks during
     `stream.disconnect()` and asserting `EBUSY` with clean teardown.
   - Run `nix develop --command just ci`, `just miri kodecs-pipewire`, and
     `just pipewire-1_0`.
   - Attribute culprit with `quest pr caused-by`:
     [#593](https://github.com/moq-dev/kodecs/pull/593) (shipped in
     `kodecs-pipewire 0.3.0`, severity `high`).

## Hosts

- linux - `kodecs-pipewire`, Miri, and `just pipewire-1_0` run on Linux.
