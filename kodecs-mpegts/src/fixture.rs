use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tracing::{Event, Metadata, Subscriber, field::Field, span};

/// Builds a transport stream packet by packet.
#[derive(Default)]
pub struct Mux {
	pub out: Vec<u8>,
	cc: HashMap<u16, u8>,
}

#[derive(Clone, Copy, Default)]
pub struct Flags {
	pub pcr: Option<u64>,
	pub random_access: bool,
	pub discontinuity: bool,
}

impl Flags {
	pub fn pcr(ticks: u64) -> Self {
		Self {
			pcr: Some(ticks),
			..Default::default()
		}
	}
}
impl Mux {
	fn cc(&mut self, pid: u16) -> u8 {
		let cc = self.cc.entry(pid).or_default();
		let out = *cc;
		*cc = (*cc + 1) & 0x0f;
		out
	}

	/// One packet on `pid`, its payload filled with the PID's low byte.
	pub fn packet(&mut self, pid: u16, flags: Flags) -> &mut Self {
		let cc = self.cc(pid);
		let mut pkt = [pid as u8; 188];
		pkt[..3].copy_from_slice(&[0x47, (pid >> 8) as u8 & 0x1f, pid as u8]);
		let marked = flags.pcr.is_some() || flags.random_access || flags.discontinuity;
		if marked {
			pkt[3] = 0x30 | cc;
			pkt[5] = u8::from(flags.discontinuity) << 7
				| u8::from(flags.random_access) << 6
				| u8::from(flags.pcr.is_some()) << 4;
			pkt[4] = 1;
			if let Some(pcr) = flags.pcr {
				let (base, ext) = (pcr / 300, pcr % 300);
				pkt[6..12].copy_from_slice(&[
					(base >> 25) as u8,
					(base >> 17) as u8,
					(base >> 9) as u8,
					(base >> 1) as u8,
					((base & 1) << 7) as u8 | 0x7e | (ext >> 8) as u8,
					ext as u8,
				]);
				pkt[4] = 7;
			}
		} else {
			pkt[3] = 0x10 | cc;
		}
		self.out.extend_from_slice(&pkt);
		self
	}
}

#[derive(Default)]
struct Warnings(Mutex<Vec<String>>);

impl Subscriber for Warnings {
	fn enabled(&self, metadata: &Metadata<'_>) -> bool {
		*metadata.level() == tracing::Level::WARN
	}

	fn event(&self, event: &Event<'_>) {
		let mut message = String::new();
		let mut counts = String::new();
		event.record(&mut |field: &Field, value: &dyn std::fmt::Debug| match field.name() {
			"message" => message = format!("{value:?}"),
			name @ ("count" | "errors" | "suppressed") => counts += &format!(" {name}={value:?}"),
			_ => {}
		});
		self.0.lock().unwrap().push(message + &counts);
	}

	fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
		span::Id::from_u64(1)
	}
	fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
	fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
	fn enter(&self, _: &span::Id) {}
	fn exit(&self, _: &span::Id) {}
}

/// Each warning `run` logs: its message, then its counts.
pub fn warnings(run: impl FnOnce()) -> Vec<String> {
	let warnings = Arc::new(Warnings::default());
	tracing::subscriber::with_default(warnings.clone(), run);
	std::mem::take(&mut *warnings.0.lock().unwrap())
}
