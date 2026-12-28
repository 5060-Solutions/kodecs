use crate::api::{self, Error, High, Matrix, QmfScratch, SbrFrame, Scratch, Signal, Stereo};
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

#[derive(Clone, Copy)]
struct History {
	window: u8,
	overlap: [f32; 1024],
}

/// An AAC-LC and HE-AAC decoder. Construction allocates all scratch and fixes the
/// output shape. Each call consumes exactly one packet in the chosen framing.
pub struct Decoder {
	config: api::Config,
	adts: bool,
	seed: u32,
	history: Vec<History>,
	windows: Vec<u8>,
	spectra: Vec<f32>,
	pcm: Vec<f32>,
	scratch: Box<Scratch>,
	fills: Vec<u32>,
	he: Option<Extension>,
}

impl Decoder {
	/// RFC 6381 codec strings for AAC-LC, HE-AAC and HE-AAC v2.
	pub fn supports(codec: &str) -> bool {
		[
			"mp4a.40.2",
			"mp4a.40.02",
			"mp4a.67",
			"mp4a.40.5",
			"mp4a.40.05",
			"mp4a.40.29",
		]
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

	fn open(config: api::Config, adts: bool) -> Self {
		let l = config.layout;
		let n = usize::from(l.front + l.side + l.back + l.lfe);
		let doubled = config.rate != config.core_rate;
		// number_of_raw_data_blocks_in_frame is two bits.
		let blocks = if adts { 4 } else { 1 };
		let slots = blocks * n;
		let channels = usize::from(config.channels);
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
			pcm: vec![0.0; blocks * channels * if doubled { 2048 } else { 1024 }],
			scratch: Box::new(Scratch::new()),
			fills: vec![0; slots],
			he: (!matches!(config.sbr, Signal::Absent)).then(|| Extension::new(n, channels)),
		}
	}

	/// Rate, channels and signalling determined at construction.
	pub fn config(&self) -> crate::Config {
		crate::Config::new(self.config)
	}

	/// Samples per output channel in one access unit.
	pub fn frame_len(&self) -> usize {
		if self.config.rate != self.config.core_rate {
			2048
		} else {
			1024
		}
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
		for (dst, src) in planes.iter_mut().zip(self.pcm.chunks_exact(n)) {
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
			for (ch, src) in self.pcm.chunks_exact(n).take(channels).enumerate() {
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
		let seed = api::packet(
			packet,
			&mut self.fills[..slots],
			self.adts,
			self.config,
			self.seed,
			&mut self.windows[..slots],
			&mut self.spectra[..slots * 1024],
		)?;
		// HE reconstruction is stateful and can reject a later payload.
		// Stage its filter state, including the core overlap, as one packet.
		if let Some(ext) = &mut self.he {
			ext.work.copy_from_slice(&ext.saved);
			ext.core.copy_from_slice(&self.history);
			if let Some(ps) = &mut ext.ps {
				*ps.work = *ps.saved;
			}
		}
		for block in 0..n / step {
			for (i, saved) in self.history.iter_mut().enumerate() {
				let h = match &mut self.he {
					Some(ext) => &mut ext.core[i],
					None => saved,
				};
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
				if let Some(ext) = &mut self.he {
					let span = self.fills[slot];
					let right = span == 1;
					let element = if right {
						i.checked_sub(1).ok_or(Error::Invalid)?
					} else {
						i
					};
					if !right {
						api::side_info(packet, span, self.config, &mut ext.work[i].frame)?;
					}
					let frame = ext.work[element].frame;
					let state = &mut ext.work[i];
					api::reconstruct(
						&frame,
						right,
						&dst[..1024],
						&mut state.high,
						&mut ext.bands,
						&mut ext.scratch,
					)?;
					let stereo = if let Some(ps) = &mut ext.ps {
						api::stereo_bands(&frame, &mut ps.work, &mut ext.bands, &mut ps.right)?
					} else {
						false
					};
					api::synthesize_bands(&ext.bands, &mut state.joined, dst, &mut ext.scratch)?;
					if let Some(ps) = &mut ext.ps {
						let (left, right) = self.pcm.split_at_mut(n);
						let out = &mut right[block * step..][..step];
						if stereo {
							api::synthesize_bands(&ps.right, &mut ext.work[1].joined, out, &mut ext.scratch)?;
						} else {
							out.copy_from_slice(&left[block * step..][..step]);
							ext.work[1].joined = ext.work[0].joined;
						}
					}
				}
			}
		}
		if let Some(ext) = &mut self.he {
			std::mem::swap(&mut ext.saved, &mut ext.work);
			std::mem::swap(&mut self.history, &mut ext.core);
			if let Some(ps) = &mut ext.ps {
				std::mem::swap(&mut ps.saved, &mut ps.work);
			}
		}
		self.seed = seed;
		Ok(())
	}
}

#[derive(Clone, Copy)]
struct State {
	frame: SbrFrame,
	high: High,
	joined: [f32; 1152],
}

struct Parametric {
	saved: Box<Stereo>,
	work: Box<Stereo>,
	right: Box<Matrix>,
}

struct Extension {
	ps: Option<Parametric>,
	scratch: Box<QmfScratch>,
	bands: Box<Matrix>,
	saved: Vec<State>,
	work: Vec<State>,
	core: Vec<History>,
}

impl Extension {
	fn new(n: usize, channels: usize) -> Self {
		let saved = vec![
			State {
				frame: SbrFrame::new(),
				high: High::new(),
				joined: [0.0; 1152],
			};
			channels
		];
		Self {
			scratch: Box::new(QmfScratch::new()),
			bands: Box::new(Matrix::new()),
			ps: (n == 1 && channels == 2).then(|| Parametric {
				saved: Box::new(Stereo::new()),
				work: Box::new(Stereo::new()),
				right: Box::new(Matrix::new()),
			}),
			work: saved.clone(),
			saved,
			core: vec![
				History {
					window: 0,
					overlap: [0.0; 1024]
				};
				n
			],
		}
	}
}
