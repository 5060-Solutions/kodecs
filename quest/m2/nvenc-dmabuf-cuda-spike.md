# [S] Spike: evaluate zero-copy DMA-BUF to CUDA import in kodecs-nvenc

## Goal

Build and run a focused hardware feasibility spike in `kodecs-nvenc` on an NVIDIA Linux host (`just nvidia`) after [Make kodecs-nvenc encode and decode async rings with pinned CUDA staging](/quest/m2/hw-async-pipeline/nvenc.md) (PR #639) lands to test whether Linux DMA-BUF fds from PipeWire, V4L2, or DRM-PRIME can be imported zero-copy into CUDA/NVENC via `cuImportExternalMemory`, EGLImage (`cuGraphicsEGLRegisterImage`), or Vulkan (`VK_EXT_external_memory_dma_buf`), reporting driver compatibility, modifier/tiling limits, `.so` dependency cost, and a keep/defer recommendation before designing any cross-crate `DmaBuf` or `kodecs-media` abstraction.

Non-goals: creating `kodecs-media`, porting FFI buffer pools (`cuda::Buffers` / `Lease`) to Rattle, or modifying `kodecs-vaapi`, `kodecs-v4l`, or `kodecs-pipewire`.

## Plan

Decided 2026-12-26 (maintainer, `/quest-import` [#653](https://github.com/moq-dev/kodecs/issues/653)):

- ✅ Close [#653](https://github.com/moq-dev/kodecs/issues/653) (declining the monolithic `kodecs-media` crate and Rattle `Lease`/`Pool` across Linux FFI crates) and plan a narrow `[S]` `kodecs-nvenc` DMA-BUF→CUDA feasibility spike (after PR #639) plus a concise NV12 evaluation note in [kodecs-h264-api-spike](/quest/m2/kodecs-h264-api-spike.md) (rejected: closing `#653` with no follow-up quest; planning a minimal metadata-only `kodecs-media` crate with `PixelFormat`, `ColorSpace`, and multi-object `DmaBuf`; planning `#653`'s bundled `[M]`–`[L]` spike as written).

Spike steps:

1. **Target the post-PR #639 async pipeline**: build against the async `kodecs-nvenc/src/cuda.rs` + `kodecs-nvenc/src/encode.rs` pipeline (`Arc<cuda::Buffer>`, async `submit`/`receive`/`flush`, pinned staging); do not touch the legacy synchronous encode path.
2. **Exercise zero-copy DMA-BUF import paths on native NVIDIA Linux (`just nvidia`)**: feed raw linear NV12 DMA-BUF fds (from DRM/V4L2/PipeWire or a synthetic DMA-BUF exporter) — plus at least one tiled/packed-RGB DRM or PipeWire buffer if available — through:
   - Direct `cuImportExternalMemory` (`CU_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD`) — verify empirically whether NVIDIA's Linux driver rejects non-Vulkan/non-NVIDIA DMA-BUF fds as expected.
   - Minimal `dlopen`-only EGLImage (`eglCreateImageKHR` + `cuGraphicsEGLRegisterImage`, falling back to EGLImage → GL texture → `cuGraphicsGLRegisterImage` if `cuGraphicsEGLRegisterImage` is refused on desktop GeForce) vs Vulkan (`VK_EXT_external_memory_dma_buf` → `OPAQUE_FD` → `cuImportExternalMemory`) interop paths. Note that `cudarc` does not expose `cuGraphics*RegisterImage` (they must be `dlopen`-resolved from `libcuda.so.1`), and `just/hw.just` currently links only `libcuda.so.1`, `libnvidia-encode.so.1`, and `libnvcuvid.so.1` into `LD_LIBRARY_PATH` (so EGL/Vulkan tests will need `libEGL.so.1` / `libvulkan.so.1` and vendor libs exposed too).
3. **Measure and report**:
   - Driver and kernel compatibility, DRM modifier/tiling constraints (linear vs tiled), and NV12 plane offset, pitch, and multi-object limits (since `cuda::Raw` and NVENC registration currently assume chroma starts `height` rows after luma at the same pitch).
   - Per-path memory representation: whether the import yields a CUDA device pointer or a CUDA array, and whether NVENC registers it directly without an intermediate GPU copy.
   - Synchronization (`DMA_BUF_IOCTL_SYNC` / `sync_file` / CUDA stream ordering) and extra runtime `.so` / binding cost (`libEGL.so.1`, `libvulkan.so.1`, manual `libcuda.so.1` symbols).
   - Latency and throughput versus PR #639's pinned-host `cuMemcpy2DAsync` staging, separating cold import + NVENC registration from a recycled pool buffer whose import and registration are cached.
4. **Pause for a maintainer decision**: stop at a `Maintainer:` decision under PR `## Waiting` with concrete measurements and a keep/revise/drop recommendation before merging any new public API.

## Hosts

- linux - requires a native NVIDIA Linux GPU host (`nixos`, RTX 3070 Ti; not WSL2 `/dev/dxg`) with DRM/DMA-BUF and `just nvidia` validation

## Required

- [Make kodecs-nvenc encode and decode async rings with pinned CUDA staging](/quest/m2/hw-async-pipeline/nvenc.md) - lands the async `cuda::Buffer` / `Encoder` pipeline first (PR #639)

## Related

- [#653](https://github.com/moq-dev/kodecs/issues/653) - closed umbrella issue that motivated this narrow feasibility spike
- [Spike: Add typed decode_access_unit, shared Yuv420, borrowed Parser units, and IDR reporting to kodecs-h264](/quest/m2/kodecs-h264-api-spike.md) - tracks the separate NV12 evaluation for `kodecs-h264`
