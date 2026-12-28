use crate::api::{self, Config, Error, QmfScratch, Scratch};
use std::fmt;

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self {
			Self::Truncated => "truncated AAC input",
			Self::Invalid => "invalid AAC data or output dimensions",
			Self::Unsupported => "unsupported AAC tool or profile",
			Self::TooLong => "AAC input exceeds the format limit",
			Self::Changed => "AAC channel layout or rate changed",
		})
	}
}
impl std::error::Error for Error {}

struct History {
	window: u8,
	overlap: [f32; 1024],
}

/// An AAC-LC decoder. Construction allocates all scratch and fixes the
/// output shape. Each call consumes exactly one packet in the chosen framing.
pub struct Decoder {
	config: Config,
	adts: bool,
	seed: u32,
	history: Vec<History>,
	windows: Vec<u8>,
	spectra: Vec<f32>,
	pcm: Vec<f32>,
	scratch: Box<Scratch>,
	upsample: Option<Upsample>,
}

impl Decoder {
	/// RFC 6381 codec strings identifying the LC core.
	pub fn supports(codec: &str) -> bool {
		["mp4a.40.2", "mp4a.40.02", "mp4a.67"]
			.iter()
			.any(|s| s.eq_ignore_ascii_case(codec))
	}

	/// Raw access units described by an MPEG-4 AudioSpecificConfig.
	pub fn new(asc: &[u8]) -> Result<Self, Error> {
		Ok(Self::open(api::parse_config(asc)?, false))
	}

	/// ADTS input. Peek at the first frame without consuming it.
	pub fn from_adts(first: &[u8]) -> Result<Self, Error> {
		Ok(Self::open(api::adts_config(first)?, true))
	}

	fn open(config: Config, adts: bool) -> Self {
		let l = config.layout;
		let n = usize::from(l.front + l.side + l.back + l.lfe);
		let doubled = config.rate != config.core_rate;
		// number_of_raw_data_blocks_in_frame is two bits.
		let slots = if adts { 4 * n } else { n };
		Self {
			config,
			adts,
			// Arbitrary. 4.6.13.3 leaves the noise sequence open.
			seed: 0x5a3c9e17,
			history: (0..n)
				.map(|_| History {
					window: 0,
					overlap: [0.0; 1024],
				})
				.collect(),
			windows: vec![0; slots],
			spectra: vec![0.0; slots * 1024],
			pcm: vec![0.0; slots * if doubled { 2048 } else { 1024 }],
			scratch: Box::new(Scratch::new()),
			upsample: doubled.then(|| Upsample::new(n)),
		}
	}

	/// Rate, channels and signalling determined at construction.
	pub fn config(&self) -> Config {
		self.config
	}

	/// Samples per output channel in one access unit.
	pub fn frame_len(&self) -> usize {
		if self.upsample.is_some() { 2048 } else { 1024 }
	}

	/// Samples per channel for a packet. ADTS groups one to four blocks.
	pub fn packet_len(&self, packet: &[u8]) -> Result<usize, Error> {
		let blocks = if self.adts {
			usize::from(api::parse_adts(packet)?.blocks)
		} else {
			1
		};
		Ok(blocks * self.frame_len())
	}

	/// Write to one buffer per channel in MPEG order. Returns the number
	/// of samples written per channel. A longer buffer keeps its tail.
	pub fn decode_planar(&mut self, packet: &[u8], planes: &mut [&mut [f32]]) -> Result<usize, Error> {
		let n = self.packet_len(packet)?;
		if planes.len() != usize::from(self.config.channels) || planes.iter().any(|p| p.len() < n) {
			return Err(Error::Invalid);
		}
		self.render(packet, n)?;
		for (dst, src) in planes
			.iter_mut()
			.zip(self.pcm[..n * self.history.len()].chunks_exact(n).cycle())
		{
			dst[..n].copy_from_slice(src);
		}
		Ok(n)
	}

	/// Write sample frames in MPEG channel order. Returns samples per channel.
	pub fn decode_interleaved(&mut self, packet: &[u8], output: &mut [f32]) -> Result<usize, Error> {
		let n = self.packet_len(packet)?;
		let channels = usize::from(self.config.channels);
		let dst = output.get_mut(..channels * n).ok_or(Error::Invalid)?;
		self.render(packet, n)?;
		if channels == 1 {
			dst.copy_from_slice(&self.pcm[..n]);
		} else if channels == 2 && n == 1024 && self.history.len() == 2 {
			api::interleave(&self.pcm[..n], &self.pcm[n..2 * n], dst).map_err(|_| Error::Invalid)?;
		} else {
			for (ch, src) in self.pcm[..n * self.history.len()]
				.chunks_exact(n)
				.cycle()
				.take(channels)
				.enumerate()
			{
				for (sample, value) in dst[ch..].iter_mut().step_by(channels).zip(src) {
					*sample = *value;
				}
			}
		}
		Ok(n)
	}

	fn render(&mut self, packet: &[u8], n: usize) -> Result<(), Error> {
		let step = self.frame_len();
		let channels = self.history.len();
		let slots = n / step * channels;
		self.seed = api::packet(
			packet,
			self.adts,
			self.config,
			self.seed,
			&mut self.windows[..slots],
			&mut self.spectra[..slots * 1024],
		)?;
		for block in 0..n / step {
			for (i, h) in self.history.iter_mut().enumerate() {
				let slot = block * channels + i;
				let dst = &mut self.pcm[i * n + block * step..][..step];
				api::render(
					&self.spectra[slot * 1024..][..1024],
					h.window,
					self.windows[slot],
					&mut h.overlap,
					&mut dst[..1024],
					&mut self.scratch,
				)
				.map_err(|_| Error::Invalid)?;
				h.window = self.windows[slot];
				if let Some(up) = &mut self.upsample {
					api::upsample(dst, &mut up.past[i], &mut up.joined[i], &mut up.scratch)
						.map_err(|_| Error::Invalid)?;
				}
			}
		}
		Ok(())
	}
}

struct Upsample {
	scratch: Box<QmfScratch>,
	past: Vec<[f32; 288]>,
	joined: Vec<[f32; 1152]>,
}
impl Upsample {
	fn new(n: usize) -> Self {
		Self {
			scratch: Box::new(QmfScratch::new()),
			past: vec![[0.0; 288]; n],
			joined: vec![[0.0; 1152]; n],
		}
	}
}
