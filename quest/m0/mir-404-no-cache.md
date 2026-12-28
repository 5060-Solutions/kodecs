# [XS] Stop Cloudflare edge-caching 404s on mir.moq.dev

## Goal

`mir.moq.dev` never serves a stale Cloudflare edge-cached HTTP 404 after
`just mir upload` publishes a content-addressed `.rpkg.zst` object, so
`just mir verify` and fresh `snek fetch` clients succeed deterministically on
the first push to `main`.

Non-goals: adding retry loops, `HEAD` pre-flight guards, or cache-busting
workarounds in `just/rattle.py` or `snek`.

## Plan

Decided 2026-12-28 (maintainer, `/quest-import` triage of
[#743](https://github.com/moq-dev/kodecs/issues/743)):

- ✅ Fix the Cloudflare CDN root cause via a Cache Rule on `moq.dev` with zero
  in-repo retry or workaround code, tracked here as a `Maintainer (action)`
  quest because all Cloudflare tokens in `bws` (including
  `cloudflare-admin-token`) currently lack `Cache Rules Write` on zone
  `moq.dev` (returning `"request is not authorized"` on
  `http_request_cache_settings`).
  - Rejected: adding a `HEAD` probe guard in `just/rattle.py` or retries in
    `snek` — works around the symptom in CI code instead of fixing the CDN.
  - Rejected: closing as transient — the same cached 404 broke `Release` 5
    times on 2026-12-28.

### Verified root cause

- Live probing of `https://mir.moq.dev/<nonexistent>.rpkg.zst` returns
  `HTTP/2 404`, `server: cloudflare`, `cache-control: max-age=14400`,
  `cf-cache-status: MISS` on the first `GET`, then `cf-cache-status: HIT` (with
  increasing `age`) on subsequent `GET`s even with `Cache-Control: no-cache`.
  (`HEAD` returns `cf-cache-status: DYNAMIC`, which is why
  `snek upload --check` passes.)
- Merge-queue `just ci` runs `just/rattle.py:359-369` (`snek fetch` plain `GET`
  on unpublished digests), poisoning Cloudflare's edge 404 cache minutes
  before `Release` (`.github/workflows/release.yml:52-63`) runs
  `just/rattle.py:397-402` (`snek upload --check` followed by `snek fetch` in a
  fresh cache).
- On 2026-12-28 this broke `Release` 5 times (runs `52226862288`,
  `52239346309`, `52242321738`, `52264696114`, `52275933571`) across
  `kodecs_srt`, `kodecs_rtsp`, `kodecs_mp4`, `kodecs_h264`, and `kodecs_h265`;
  R2 `last-modified` confirmed every upload succeeded before `just mir verify`
  received the cached 404.

### Cloudflare Cache Rule specification

On Cloudflare zone `moq.dev` (zone ID `6e4171f84c4faa5bb2c9549723eda5d7`, R2
custom domain `mir.moq.dev` on bucket `mir-moq-dev`):

- **Phase**: `http_request_cache_settings` (Cache Rules)
- **Expression**: `(http.host eq "mir.moq.dev")`
- **Action**: `set_cache_settings` with `edge_ttl` (`mode: "respect_origin"`
  and `status_code_ttl` setting `status_code: 404`, or `400..499`, to
  `value: 0`—verify `0` vs `-1`/no-store against current Cloudflare Cache Rules
  docs before applying) so 404 responses are never served stale from edge cache
  while `200` responses remain cached for immutable content-addressed
  `.rpkg.zst` objects.

Once the rule is active and verified, delete this quest in one PR to close
[#743](https://github.com/moq-dev/kodecs/issues/743).

## Waiting

- Maintainer (action): add the `http_request_cache_settings` Cache Rule on
  Cloudflare zone `moq.dev` (`6e4171f84c4faa5bb2c9549723eda5d7`) matching
  `(http.host eq "mir.moq.dev")` with `edge_ttl` `status_code_ttl` set to `0`
  for HTTP `404` (or `400..499`) while keeping `200` cached—or grant
  `Cache Rules Write` on zone `moq.dev` to `cloudflare-admin-token` in `bws` so
  an agent can apply it via API. Verify with two consecutive `GET` requests
  (use `curl -sS -D - -o /dev/null`, not `-I`/`HEAD` which already returns
  `DYNAMIC`) to a fresh nonexistent `.rpkg.zst` URL on `https://mir.moq.dev/`
  confirming the second `GET` does not return `cf-cache-status: HIT`, and
  confirm a known published `.rpkg.zst` (using the `rpkg.json` digest from any
  `*/mir/rpkg.sha256`, e.g. `kodecs-mp4/mir/rpkg.sha256`) still returns
  `HTTP/2 200` and caches normally (`cf-cache-status: HIT` on repeat `GET`). Once verified, delete this quest to
  close `#743`.

## Closes

- [#743](https://github.com/moq-dev/kodecs/issues/743)
