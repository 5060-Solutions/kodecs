// Vendored from discord/cros-codecs (BSD-3-Clause): the H.265 DPB. kodecs-h265 parses its syntax,
// and kodecs-h264 has both the syntax and the DPB of H.264.
pub mod h265;

/// A video coding format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Codec {
	/// H.264 (AVC).
	H264,
	/// H.265 (HEVC).
	H265,
	/// AV1 Main profile, encode only.
	Av1,
}
