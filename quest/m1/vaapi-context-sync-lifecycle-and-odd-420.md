# [M] Recover wedged VA-API contexts, poison sessions on ambiguous sync failure, and reject odd 4:2:0 dimensions

## Goal

Recover from failed `vaRenderPicture`/`vaEndPicture` calls in `kodecs-vaapi`
without reusing a wedged context (restarting a rebuilt encoder at an IDR with
fresh coded buffers). Keep GPU DMA safe on ambiguous `vaSyncSurface` failures
by failing the session closed and retaining in-flight handles, while recycling
normally after confirmed completion (`Ready`/`Skipped`) even on corrupt
pictures. Reject empty or odd 4:2:0 imports, NV12 resizes, and downloads before
they can truncate a chroma row or split a UV pair.

Keep the asynchronous submit/receive pipeline from [#636](https://github.com/moq-dev/kodecs/pull/636).

Non-goals: per-session retire-and-replace resource pools that keep running
after a GPU hang or unknown `vaSyncSurface` failure (cut as defensive
over-engineering; callers recreate the session on device/sync loss just as in
`kodecs-nvenc`).

## Plan

Decided 2026-12-26 (pruned from PR #643 / #665):

- ✅ **Fail closed on ambiguous `vaSyncSurface` failures instead of
  retire-and-replace**: after a failed `vaSyncSurface`, query
  `Surface::ready()` (`surface.rs`). When it confirms `Ready` or `Skipped`
  (normal corrupt-stream decode errors such as iHD's
  `VA_STATUS_ERROR_DECODING_ERROR` or `VA_STATUS_ERROR_OPERATION_FAILED` after
  going idle), report the failure and recycle resources normally so healthy
  sessions keep recovering as documented in `kodecs-vaapi/MIGRATE.md`. For any
  other status (still busy, unknown status, or query error), assume GPU DMA may
  still be in flight: **poison the session permanently**, keep the in-flight VA
  handles, staging/coded buffers, pinned references, `Arc<DmaBuf>`, and a
  `Display` clone out of teardown/reuse (leaking them if necessary so
  `vaDestroy*`/`vaTerminate` and producer `Arc::try_unwrap` cannot race with
  live DMA), and reject subsequent calls so the caller drops and recreates the
  session (rejected: #665's one-job retire-and-replace state machine allocating
  replacement ring slots/recon surfaces mid-flight and re-polling retired jobs
  across context/size/sequence changes — excessive defensive complexity across
  six modules for a rare GPU hang/reset).

### Fail-closed DMA ownership on ambiguous sync failures

- **Encode** (`encode.rs`): track sync completion separately from sync error in
  `Slot::sync` (instead of setting `job.synced = true` before waiting) across
  `receive`, `flush`, recovery, and `Drop`. Check `Surface::ready()` on sync
  failure (querying the direct import for `Source::Direct` and the slot input
  otherwise). On confirmed idle, recycle normally; on ambiguous failure, mark
  the encoder dead and retain/leak all in-flight slots' input surfaces, staging
  images, coded buffers, recon surfaces, `Arc<DmaBuf>` shares, and a `Display`
  clone (including `submit_nv12`'s upload cleanup sync on failed submission).
- **Decode** (`decode.rs`): in `Target::sync` (covering `receive`,
  `receive_exported`, `retire`, and `Target::drop`) and
  `ExportedFrame::from_surface`, check `Surface::ready()` on sync failure. On
  confirmed idle, preserve `Target::failed` (so later references report
  `MissingReference`) and recycle normally; on ambiguous failure, mark the
  decoder dead and retain/leak the in-flight target, pinned
  `Arc<PooledSurface>` references, and a `Display` clone.
- **VPP & staging** (`vpp.rs`, `image.rs`, `surface.rs`, `pool.rs`): add a
  lightweight retired flag on `Surface` / `PooledSurface` honoured by `Drop`
  (refusing pool return and skipping `vaDestroySurfaces` while keeping the
  backing descriptor and `Display` alive, matching `kodecs-nvenc`'s
  `cuda::Buffer`). On ambiguous `run_blit` or `ImageMut::put` sync failure,
  retire the active surface(s) and staging `Created` image and mark the
  `Processor` dead so the caller recreates it.

### Recover a wedged context

After a successful `vaBeginPicture`, a failed `vaRenderPicture` or
`vaEndPicture` can leave a `VAContext` mid-picture. Invalidate and rebuild it
before the next submission, as `Processor::convert` already does:

- **Encode** (`encode.rs`): distinguish pre-`vaBeginPicture` failures from
  mid-picture render/end failures in `Encoder::encode_surface`. Before
  rebuilding, drain or discard pending slots under the sync policy above,
  recreate every slot's `EncCodedBuffer` on the new context, clear `reference`,
  set `counter = 0`, and set `reset_rate_control = true`. Update the recovery
  notes in `submit_nv12` / `submit_dmabuf` / `MIGRATE.md` and keep depth-one
  P-picture recovery after confirmed completion intact.
- **Decode** (`decode.rs`): in `run`, invalidate the affected `Sequence`
  context for H.264 and H.265 while preserving queued output; sync pending
  reference pictures before a rebuilt context names them and reject any failed
  reference.

### Reject empty or odd 4:2:0 dimensions

- In `dmabuf.rs`, require nonzero even width and height for `YUV420` and
  `YUV420_10` in `DmaBuf::import_owned` before creating surfaces (covering
  `import`, `from_prime_cropped`, and `submit_dmabuf`; leave RGB and 4:2:2
  rules unchanged).
- Reject odd or zero NV12 dimensions in `Processor::resize` before allocating a
  destination and in `pack_nv12` before touching the output buffer.

### Verification

- Extend `kodecs-vaapi/src/mock.rs` to model wedged contexts on injected
  render/end failures and per-surface sync status (`Ready`, `Skipped`, busy,
  query error).
- Test:
  - Wedged context rebuild in encode (fresh coded buffers, IDR + rate-control
    reset) and decode (reference sync across contexts); update
    `a_refused_dmabuf_is_told_from_a_failed_encode` in `encode/test.rs` so
    failed-submit cases require an IDR while pre-encode import/VPP refusals
    keep the original keyframe flag.
  - Corrupt pictures (`Ready`/`Skipped` on sync failure) recycle normally with
    no leak; ambiguous sync failure poisons the session, keeps live handles and
    `Arc<DmaBuf>` out of reuse/teardown, and rejects subsequent calls. Name
    intentional leak tests `leaks_*` and exclude them from normal VA-API Miri
    shards in `just/gate.just`, running them separately with
    `-Zmiri-disable-isolation -Zmiri-ignore-leaks` (matching NVENC).
  - Odd width, odd height, zero, and valid even sizes across direct/cropped
    imports, resize, and `pack_nv12` (plus odd RGB input).
- Run `nix develop --command just ci`, `just miri kodecs-vaapi`, and
  `just vaapi` on a VA-API host when available (noting any hardware gap in the
  PR).

## Hosts

- linux - `kodecs-vaapi` builds and runs mock tests on Linux
