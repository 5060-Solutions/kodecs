# [M] Close the MP4 adapter gaps and repeat the pre-publish evaluation

## Goal

Keep `kodecs-mp4` unpublished until the uncommitted `[patch.crates-io]`
evaluation in `moq-dev/moq` can remove the container's `mp4-atom` readers and
metadata preflight while preserving the public API, wire bytes and resource
bounds. The recording writer, repair, chapter formats, large-file support,
examples and offline archive are covered by [#761](https://github.com/moq-dev/kodecs/pull/761).

## Plan

Decided 2026-12-28 (afk, /quest-afk): Drop the trial at
[moq a37df1a](https://github.com/moq-dev/moq/commit/a37df1a8b442906363663532a07ad53accdad6c5)
and retain the first-release gate. The writer passed the downstream recording
tests, including legacy chapter repair. The wider swap changed the HLS
packaging digest, rejected durationless runs used by the producer and lost
error distinctions. The MoQ quest already allows pre-publication evaluation.

1. Preserve limited-memory, forward-only fast-start import and the metadata
   needed to reauthor individual tracks, including transforms and codec
   entries. Keep Rattle box layouts private. Bridge `trex` defaults without
   synthesizing a dummy init. Cover the producer's open-GOP case, `tfhd`
   description selection, sample counts, base offsets, empty samples and
   short media with differential fixtures. Keep malformed-input checks.
2. Repeat [moq's evaluation](https://github.com/moq-dev/moq/blob/main/quest/0.24/kodecs-mp4.md)
   in a local patch that never lands. Rewire `moq-mux`'s `container/{fmp4,mp4,isobmff}`
   and init inspection in its consumers. Remove `fmp4/metadata.rs` once no
   untrusted input reaches the recursive atom decoder. Account for remaining
   `mp4-atom` callers in catalog, rotation, codecs and MKV separately.
   Compare non-test LOC, incremental builds, mux/HLS/CLI tests, fuzz targets
   and the `containers` and `export` benchmarks. On drop, report the findings
   and stop before publication.
3. Only on keep, land with `release = false`. Follow the first-release steps in
   `.release-plz.toml`. The maintainer publishes from the landed tree with a
   short-lived token, tags `kodecs-mp4-v<version>` and configures Trusted
   Publishing for `moq-dev/kodecs`, `release.yml`, environment `publish`.
   Then remove the exclusion and list the crate in root `README.md` and
   `llms.txt`.

## Hosts

- linux - Rattle proofs and the merge gate

## Closes

- [#540](https://github.com/moq-dev/kodecs/issues/540)
