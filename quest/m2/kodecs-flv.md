# [XS] Publish the first kodecs-flv release

## Goal

`kodecs-flv` is on crates.io and release-plz manages its later versions, so
`moq-dev/moq` can adopt it by version.

## Plan

- Follow the new crate steps in `.release-plz.toml`: publish the landed tree,
  tag that commit `kodecs-flv-v<version>`, and add the trusted publisher.
  Run `python just/rattle.py release cargo publish -p kodecs-flv` in the
  development shell. A plain `cargo publish` omits the generated Rust.
- Then delete the crate's `release = false` entry from `.release-plz.toml` and
  this quest in one PR, which closes the issue.

## Waiting

- Maintainer (action): publish the first `kodecs-flv` version by hand, tag it,
  and add its crates.io trusted publisher as `.release-plz.toml` describes.
  `cargo info kodecs-flv --registry crates-io` shows the version once done.

## Closes

- [#542](https://github.com/moq-dev/kodecs/issues/542)

## Related

- [moq-dev/moq#13816](https://github.com/moq-dev/moq/issues/13816) - `moq` adoption that waits on the published crate
