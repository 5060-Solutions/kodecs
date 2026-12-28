# [S] Preserve stored H.265 PPS across transient incompatible SPS updates

## Goal

In the graduated native Rattle `kodecs-h265` parser, a PPS whose lazy reparse
fails against a transient incompatible SPS update stays stored so slices can
reparse and use it once a compatible SPS returns, without altering
`Parser::pps`'s documented lookup contract.

Keep evicting a malformed replacement PPS in `parse_pps`, as tested by
`damage_after_the_syntax_it_needs`. Only lazy reparse changes.

## Plan

- **Location**: `rattle/kodecs_h265/src/parser.rt:195-215` (`Parser::refresh`,
  specifically the error arm that removes the stored PPS):
  ```rust
  Err(error) => {
      self.pps.remove(&id);
      Err(error)
  }
  ```
- **State sequence**:
  1. Parse `SPS_A` (`sps_id = 0`) and `PPS 0` (referencing `sps_id = 0`, valid
     under `SPS_A` — e.g., with tile rows/columns fitting `SPS_A`).
  2. Parse `SPS_B` (`sps_id = 0`, e.g., smaller picture dimensions that make
     `PPS 0`'s tiles invalid under `SPS_B`).
  3. Parse a slice header referencing `PPS 0`: `Parser::refresh(0)` reparses
     `PPS 0` against `SPS_B`, fails, and permanently removes `PPS 0` from
     `self.pps`.
  4. Later, `SPS_A` (`sps_id = 0`) arrives again without resending `PPS 0`,
     followed by a valid slice referencing `PPS 0`.
- **Observable failure**: Every subsequent slice fails permanently with
  `ParseError::MissingPps(0)` even though PPS 0 was valid and SPS_A returned.

Implementation steps:

1. In the graduated `kodecs-h265` parser's `Parser::refresh`, remove the
   `self.pps.remove(&id)` eviction so a reparse error returns `Err` while leaving
   the stored PPS syntax intact in `self.pps` for lazy reparse once a compatible
   SPS returns.
2. Add a unit test in `kodecs-h265`: parse `SPS_A` + `PPS 0` -> switch to
   incompatible `SPS_B` + verify `parse_slice` fails -> restore `SPS_A`
   without resending `PPS 0` -> verify `parse_slice` referencing `PPS 0`
   succeeds again.
3. Verify with `nix develop --command just ci` and `just reference`.

## Hosts

- linux - `just ci`, `just reference`, and Rattle proof checks run on Linux
