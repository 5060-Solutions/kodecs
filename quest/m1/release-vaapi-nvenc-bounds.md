# [XS] Release kodecs-nvenc carrying #621 decoder bounds

## Goal

Confirm `kodecs-nvenc >= 0.6.2` carrying [#621](https://github.com/moq-dev/kodecs/pull/621)
(NVDEC decoder allocation bounds and missing-reference refusal) is published on
crates.io so `moq-dev/moq`'s
`quest/0.22.0/security-hardening/hw-decode-single-picture-au.md` can proceed,
and close [#633](https://github.com/moq-dev/kodecs/issues/633).

Non-goals: adding `redundant_pic_cnt > 0` code changes (already landed in
[#621](https://github.com/moq-dev/kodecs/pull/621) at
`kodecs-vaapi/src/decode.rs:707-710` and already published in
`kodecs-vaapi 0.8.0` at `df239a9859`); bumping `moq-dev/moq`'s `Cargo.lock`
here; unpacking tarballs or re-running GPU suites against the release tag.

## Role

- advice

## Plan

Imported from [#633](https://github.com/moq-dev/kodecs/issues/633) and trimmed
2026-12-26 (updated now that `kodecs-vaapi-v0.8.0` already descends from
`6907f9ffe3` and removed redundant tarball-unpack/hardware-retest ceremony).

Steps once the maintainer merges release PR
[#561](https://github.com/moq-dev/kodecs/pull/561) (or a later `release-plz` PR
covering `6907f9ffe3`):

1. Confirm `.github/workflows/release.yml` succeeded on `main`, pushed tag
   `kodecs-nvenc-v0.6.2` (or newer) descending from `6907f9ffe3` (`#621`), and
   crates.io serves that version (`kodecs-vaapi-v0.8.0` already descends from
   `6907f9ffe3`).
2. Delete this quest (closing [#633](https://github.com/moq-dev/kodecs/issues/633)).

## Waiting

- Maintainer (action): review and land release PR [#561](https://github.com/moq-dev/kodecs/pull/561) (or a superseding `release-plz` release PR containing `#621`), and confirm `.github/workflows/release.yml` publishes `kodecs-nvenc >= 0.6.2` to crates.io. Verify via `git tag --contains 6907f9ffe3 --list 'kodecs-nvenc-v*'` and crates.io metadata.

## Closes

- [#633](https://github.com/moq-dev/kodecs/issues/633)

## Related

- [PR #621](https://github.com/moq-dev/kodecs/pull/621) - landed VA-API/NVDEC bounds and `kodecs-vaapi/src/decode.rs:707-710` `redundant_pic_cnt > 0` skipping on `main`
- [PR #561](https://github.com/moq-dev/kodecs/pull/561) - open `release-plz` PR queuing `kodecs-nvenc 0.6.2`
