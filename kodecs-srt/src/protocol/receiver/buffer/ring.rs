//! Sparse packet storage. The directory wraps at a power of two that covers the window
//! and divides the 31-bit sequence space. Two live sequence numbers can never alias.

use crate::packet::{DataPacket, PacketLocation, SeqNumber};

const SLOTS: usize = u64::BITS as usize;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct Page {
	packets: [Option<DataPacket>; SLOTS],
	present: u64,
	/// Length at both ends of each contiguous, consistently framed fragment run.
	/// Only endpoints are queried when two runs join or a FIRST is polled.
	runs: [u32; SLOTS],
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(super) struct Ring {
	pages: Box<[Option<Box<Page>>]>,
	first: Option<SeqNumber>,
	head: SeqNumber,
	base: u64,
}

impl Ring {
	pub(super) fn new(window: usize, head: SeqNumber) -> Self {
		let pages = window.div_ceil(SLOTS).next_power_of_two();
		Self {
			pages: vec![None; pages].into_boxed_slice(),
			first: None,
			head,
			base: 0,
		}
	}

	fn index(&self, seq: SeqNumber) -> (usize, usize) {
		let n = self.base + u64::from(seq - self.head);
		((n as usize / SLOTS) & (self.pages.len() - 1), n as usize % SLOTS)
	}

	pub(super) fn get(&self, seq: SeqNumber) -> Option<&DataPacket> {
		let (page, slot) = self.index(seq);
		self.pages[page].as_ref()?.packets[slot]
			.as_ref()
			.filter(|data| data.seq_number == seq)
	}

	pub(super) fn front(&self) -> Option<&DataPacket> {
		self.get(self.first?)
	}

	fn run(&self, seq: SeqNumber) -> u32 {
		let (page, slot) = self.index(seq);
		self.pages[page].as_ref().expect("received endpoint").runs[slot]
	}

	fn set_run(&mut self, seq: SeqNumber, count: u32) {
		let (page, slot) = self.index(seq);
		self.pages[page].as_mut().expect("received endpoint").runs[slot] = count;
	}

	pub(super) fn message_len(&self, first: &DataPacket) -> Option<usize> {
		if first.message_loc == PacketLocation::ONLY {
			return Some(1);
		}
		if first.message_loc != PacketLocation::FIRST {
			return None;
		}
		let count = self.run(first.seq_number);
		let last = self.get(first.seq_number + (count - 1))?;
		last.message_loc
			.contains(PacketLocation::LAST)
			.then_some(count as usize)
	}

	pub(super) fn insert(&mut self, data: DataPacket, start: SeqNumber) {
		let seq = data.seq_number;
		let fragmented = data.message_loc != PacketLocation::ONLY;
		let (index, slot) = self.index(seq);
		let page = self.pages[index].get_or_insert_with(|| {
			Box::new(Page {
				packets: std::array::from_fn(|_| None),
				present: 0,
				runs: [1; SLOTS],
			})
		});
		debug_assert!(page.packets[slot].is_none());
		page.packets[slot] = Some(data);
		page.present |= 1 << slot;
		self.first = Some(self.first.map_or(seq, |first| first.min(seq)));
		if fragmented {
			self.join(seq, start);
		}
	}

	/// A new packet can only touch the right end of its predecessor's run and
	/// the left end of its successor's. Expiry may have trimmed the left run.
	fn join(&mut self, seq: SeqNumber, start: SeqNumber) {
		let packet = self.get(seq).unwrap();
		let connects = |a: &DataPacket, b: &DataPacket| {
			a.message_number == b.message_number
				&& !a.message_loc.contains(PacketLocation::LAST)
				&& !b.message_loc.contains(PacketLocation::FIRST)
		};
		let left = if self.get(seq - 1).is_some_and(|prev| connects(prev, packet)) {
			self.run(seq - 1).min(seq - start)
		} else {
			0
		};
		let right = if self.get(seq + 1).is_some_and(|next| connects(packet, next)) {
			self.run(seq + 1)
		} else {
			0
		};
		let count = left + 1 + right;
		self.set_run(seq - left, count);
		self.set_run(seq + right, count);
	}

	/// Skip whole empty pages. A partial first and last page can share a directory entry.
	pub(super) fn next(&self, mut seq: SeqNumber, end: SeqNumber) -> Option<SeqNumber> {
		while seq != end {
			let (index, slot) = self.index(seq);
			let left = end - seq;
			if let Some(page) = &self.pages[index] {
				let offset = (page.present >> slot).trailing_zeros();
				if offset < u64::BITS && offset < left {
					return Some(seq + offset);
				}
			}
			seq += left.min((SLOTS - slot) as u32);
		}
		None
	}

	#[inline]
	pub(super) fn remove(&mut self, seq: SeqNumber, end: SeqNumber) -> DataPacket {
		let (index, slot) = self.index(seq);
		let page = self.pages[index].as_mut().expect("received page");
		let data = page.packets[slot].take().expect("received packet");
		debug_assert_eq!(data.seq_number, seq);
		page.present &= !(1 << slot);
		if page.present == 0 {
			self.pages[index] = None;
		}
		if self.first == Some(seq) {
			self.first = self.next(seq + 1, end);
		}
		data
	}

	pub(super) fn clear(&mut self) {
		self.pages.fill(None);
		self.first = None;
	}

	pub(super) fn advance_to(&mut self, head: SeqNumber) {
		let offset = head - self.head;
		if offset < SeqNumber::MAX_DIFF {
			self.base += u64::from(offset);
			self.head = head;
		}
	}

	#[cfg(test)]
	pub(super) fn allocated_slots(&self) -> usize {
		self.pages.iter().flatten().count() * SLOTS
	}

	#[cfg(any(test, feature = "fuzz"))]
	pub(super) fn assert_bounded(&self, start: SeqNumber, end: SeqNumber) {
		let mut first = None;
		for (index, page) in self.pages.iter().enumerate() {
			let Some(page) = page else { continue };
			assert_ne!(page.present, 0);
			for (slot, data) in page.packets.iter().enumerate() {
				assert_eq!(page.present & (1 << slot) != 0, data.is_some());
				if let Some(data) = data {
					let seq = data.seq_number;
					assert!(seq - start < end - start);
					assert_eq!(self.index(seq), (index, slot));
					first = Some(first.map_or(seq, |other| seq.min(other)));
				}
			}
		}
		assert_eq!(first, self.first);
	}
}
