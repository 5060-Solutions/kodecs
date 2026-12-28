# [XS] Publish the first kodecs-mp4 release

## Goal

`kodecs-mp4` is on crates.io and release-plz manages later versions, so
`moq-dev/moq` can adopt it by version.

## Plan

Decided 2026-12-28 (afk, /quest-afk): keep the crate after the
[pre-publish evaluation](https://github.com/moq-dev/kodecs/pull/772).
The local adapter preserves the HLS packaging digest and distinguishes
the fragment and index failures checked by the downstream suites.

- Follow the new crate steps in `.release-plz.toml`. Run
  `python just/rattle.py release cargo publish -p kodecs-mp4` in the
  development shell from the landed tree to include the generated Rust.
  Tag that commit `kodecs-mp4-v<version>` and add the trusted publisher.
- Then delete the crate's `release = false` entry and this quest in one PR.
  Update the unreleased entries in `README.md` and `llms.txt` there too.

## Waiting

- Maintainer (action): publish the first `kodecs-mp4` version by hand, tag it,
  and add its crates.io trusted publisher as `.release-plz.toml` describes.
  `cargo info kodecs-mp4 --registry crates-io` shows the version once done.

## Related

- [#540](https://github.com/moq-dev/kodecs/issues/540) - container extraction
- [moq-dev/moq#13816](https://github.com/moq-dev/moq/issues/13816) - adoption after publication
