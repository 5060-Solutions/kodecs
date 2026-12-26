# [M] Collapse kodecs-vaapi private buffer wrappers, GenericValue, and strided plane helpers

## Goal

Remove `kodecs-vaapi`'s private `cros-libva` wrapper layers and duplicated
internal plumbing without breaking its public API: construct named
`bindings::VA*` parameter structs directly on the stack via typed `Context`
helpers instead of boxed positional constructors and nested `BufferType` enums,
delete the private `GenericValue` wrapper, unify checked strided NV12 plane
bounds validation between `encode.rs` and `decode.rs`, and add an internal
single-surface creation helper.

Non-goals: changing `kodecs-vaapi`'s public API, modifying `Picture`
sync/retirement or wedged-context recovery
([vaapi-context-sync-lifecycle-and-odd-420.md](/quest/m1/vaapi-context-sync-lifecycle-and-odd-420.md)),
or replacing `kodecs-vaapi/src/bindings/libva.rs` bindgen output.

## Plan

1. **Collapse private `buffer/` wrapper layer (`kodecs-vaapi/src/buffer.rs`, `buffer/{av1,enc_misc,h264,hevc,proc_pipeline}.rs`)**:
   - `mod buffer;` is crate-private (`kodecs-vaapi/src/lib.rs`), yet retains
     `cros-libva`'s public-API indirection: six nested wrapper enums
     (`BufferType`, `PictureParameter`, `SliceParameter`, `IQMatrix`,
     `EncSequenceParameter`, `EncPictureParameter`, `EncSliceParameter`,
     `EncMiscParameter`), per-buffer heap `Box::new` allocations that live only
     for a synchronous `vaCreateBuffer` copy, and 15-to-40-argument positional
     constructors (`#![expect(clippy::too_many_arguments)]`) where swapping
     adjacent integer fields compiles silently.
   - Replace `Context::create_buffer(self: &Rc<Self>, type_: BufferType)` /
     `Buffer::new(context, BufferType)` (keeping the existing
     `Context::create_enc_coded`) with direct, stack-borrowed helpers on
     `Context` (and `Buffer`):
     - `create_param<T>(self: &Rc<Self>, kind: VABufferType::Type, data: &T) -> Result<Buffer, VaError>`
       (used for all parameter buffers, including H.264 slice parameters, since
       `kodecs-vaapi/src/decode.rs` submits one `VASliceParameterBufferH264`
       per slice and `add_slice_parameter` has no multi-element caller)
     - `create_bytes(self: &Rc<Self>, kind: VABufferType::Type, data: &[u8]) -> Result<Buffer, VaError>`
       (for `VASliceDataBufferType` and `VAEncPackedHeaderDataBufferType`, also
       eliminating unnecessary `Vec<u8>` ownership transfers where slices suffice)
   - Migrate `decode.rs`, `decode/h265.rs`, `encode.rs`, `encode/h265.rs`,
     `encode/av1.rs`, and `vpp.rs` to construct named `bindings::VA*` structs
     directly, keeping only small stack-allocated
     `#[repr(C)] MiscEncParamBuffer<T>` (dropping `new_boxed`) and
     bitfield-helper functions where bindgen unions need clean initialization:
     - **Explicit non-reserved fields (no silent zeroing of sentinels)**: write
       out every non-reserved field explicitly and restrict `..Default::default()`
       strictly to `va_reserved` padding arrays so non-zero sentinels
       (`macroblock_info: VA_INVALID_ID`, `0xff` collocated index in
       `encode/h265.rs`, invalid ref-list entries) cannot silently default to
       zero.
     - **Field-by-field migration verification (Miri-safe)**: because `mock.rs`
       drops encode parameter buffers into `Contents::Other`, verify each
       migrated `bindings::VA*` struct against the old wrapper's output in unit
       tests by comparing every named field and each bitfield union's integer
       value (never reading raw `&[u8]` bytes across `#[repr(C)]` padding,
       which is UB under `just miri kodecs-vaapi`) before deleting each wrapper
       module.
   - Delete `buffer/{av1,h264,hevc,proc_pipeline}.rs` and the dead enum
     dispatch in `buffer.rs`, migrating `buffer/proc_pipeline/test.rs`'s
     null-pointer regression test (`the_parameters_point_at_nothing`) into
     `vpp.rs` or `buffer/test.rs`.
   - Update the two `cros-libva` disposition rows in `kodecs-vaapi/README.md`
     (`9f3c0d92` packed-header bindings location and `ed9c63b7` borrowed input
     buffers) so future `upstream-sync` runs accurately record that
     `create_bytes(&[u8])` is a crate-private internal simplification with no
     public API change.
2. **Delete private `generic_value.rs` wrapper and collapse redundant attribute queries (`kodecs-vaapi/src/generic_value.rs`, `config.rs`, `encode.rs`, `encode/h265.rs`, `encode/av1.rs`)**:
   - `GenericValue` carries only `Integer(i32)` (its `Float`, `Pointer`, and
     `Func` variants hold no payload) and is read solely via `limits` and
     `alignment` (called from `limits`, `h265::round`, `h265::Stream::new`,
     and `av1::Stream::new`).
   - Query `va_config.query_surface_attributes()` once in `Encoder::new` and
     once in `encode::probe`, pass `&[VASurfaceAttrib]` down to `limits`,
     `alignment`, `h265::round`, `h265::Stream::new`, and `av1::Stream::new`
     (preserving `limits`'s error propagation and `alignment`'s `(1, 1)`
     fallback when the alignment attribute is absent or unavailable), extract
     values via a small `surface_attrib_i32(attrs: &[VASurfaceAttrib], attr_type) -> Option<i32>`
     helper (reading the integer union member only when
     `type_ == VAGenericValueTypeInteger`), and delete `generic_value.rs`,
     `GenericValueError`, `QuerySurfaceAttributesError`, and
     `Config::query_surface_attributes_by_type`.
   - Unit-test `surface_attrib_i32` directly on hand-constructed
     `VASurfaceAttrib` slices (matching integer, non-integer ignored, missing)
     since the mock display reports no surface attributes.
3. **Unify strided NV12 plane bounds validation (`kodecs-vaapi/src/image.rs`, `encode.rs`, `decode.rs`)**:
   - `encode.rs` (`fill_plane`) writes into an initialized `&mut [u8]` while
     `decode.rs` (`copy_plane`) appends into a reserved uninitialized
     `Vec<u8>` (checking spare capacity to avoid zero-filling ~12 MB per 4K
     frame), yet both repeat the same checked strided-plane bounds arithmetic
     (`(rows - 1).checked_mul(pitch).and_then(...)`).
   - Factor only the checked strided-plane bounds validator into `image.rs`
     (preserving all overflow, pitch, and even-dimension invariants landed by
     [vaapi-context-sync-lifecycle-and-odd-420.md](/quest/m1/vaapi-context-sync-lifecycle-and-odd-420.md)),
     and keep the two short directional copy loops (`fill_plane` and
     `copy_plane`) so readback never zero-fills its destination buffer.
4. **Add internal single-surface creation helper (`kodecs-vaapi/src/display.rs`, `dmabuf.rs`, `pool.rs`, `encode.rs`, `testing.rs`)**:
   - Every internal caller of `Display::create_surfaces` passes a 1-element
     `vec![...]` and calls `.pop().ok_or_else(...)`. Add
     `Display::create_surface` (keeping public `Display::create_surfaces`
     intact for semver compatibility) and migrate all internal call sites.
5. **Verification**:
   - Keep `kodecs-vaapi`'s public API unchanged (`just semver` clean).
   - Run `nix develop --command just ci`, `just miri kodecs-vaapi`, and
     `just vaapi` on an Intel or AMD VA-API host when available (noting any
     hardware gap in the PR).

## Hosts

- linux - `kodecs-vaapi` builds and runs mock, Miri, and VA-API tests on Linux

## Required

- [Recover wedged VA-API contexts, poison sessions on ambiguous sync failure, and reject odd 4:2:0 dimensions](/quest/m1/vaapi-context-sync-lifecycle-and-odd-420.md) - lands the odd-4:2:0 and context/session-poisoning fixes across `encode.rs`, `decode.rs`, `image.rs`, `pool.rs`, `dmabuf.rs`, and `vpp.rs` before this cleanup rewrites those files

## Related

- [PR #663](https://github.com/moq-dev/kodecs/pull/663) - in-flight H.264 VA-API DPB rollback fixes in `decode.rs`
