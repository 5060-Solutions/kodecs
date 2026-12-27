# [XS] Bump the shared snek pin after the container-safe release

## Goal

Bump the repository-wide `snek` pin to the first container-safe release, and
adopt its native ARM64 proving pin when that release includes it. This removes
the `/proc` sandbox failure for every `.rt` quest on self-hosted `public` CI
runners. The maintainer decision removes the stale `- x86_64` bullets now, and
`azure-arm` becomes a peer proving host as soon as the ARM64 pin is available.

## Plan

The pin bump is deliberately separate from shared workspace plumbing. Keep the
plumbing ready today, then make this small update as soon as the upstream
release is available.

- Bump `snek` in `snek.toml` to `snek-v0.1.1` or newer and put the four
  platform checksums from `SHA256SUMS` in `nix/<release-tag>.json`.
- Enable the `aarch64-linux` `rattle-root` and multi-architecture `snek` pins
  when that release provides them.
- Verify `.rt` proving and package materialization on the self-hosted `public`
  runners. The first real `.rt` quest exercises this path because shared
  plumbing deliberately adds no throwaway crate. If ARM64 support is absent
  from `snek-v0.1.1`, land the container-safe pin and take the tiny ARM64 pin
  follow-up when it is published.

## Hosts

- linux - run the pin and proving checks on Linux, including `azure-arm` once
  the upstream ARM64 pin is present.

## Waiting

- kixel-ai/rattle2: [#510](https://github.com/kixel-ai/rattle2/issues/510) (ARM64 native `rattle` build & parity) and [#521](https://github.com/kixel-ai/rattle2/issues/521) (bwrap-free `snek` plan) are merged. [#525](https://github.com/kixel-ai/rattle2/issues/525) (drop `bwrap` completely from `snek`) is open ahead of the next `snek` release (`snek-v0.1.1` / `snek-v0.2.0`).
