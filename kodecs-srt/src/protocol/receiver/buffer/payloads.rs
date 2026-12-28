use std::collections::VecDeque;

use bytes::Bytes;

const SLOTS: u64 = u64::BITS as u64;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct Page {
	slots: [Option<Bytes>; SLOTS as usize],
	held: u32,
}

/// The payloads of the packets that arrived, by their places in the stream. A page is there only
/// while it holds one, so memory follows what arrived and not what its sequence numbers span.
#[derive(Clone, Debug, Default, Eq, PartialEq, Hash)]
pub(super) struct Payloads {
	/// The first place that may still hold one, in the first page.
	start: u64,
	pages: VecDeque<Option<Box<Page>>>,
}

impl Payloads {
	/// Keeps the payload of a place at or after the start.
	pub(super) fn insert(&mut self, place: u64, payload: Bytes) {
		let index = (place / SLOTS - self.start / SLOTS) as usize;
		if index >= self.pages.len() {
			self.pages.resize(index + 1, None);
		}
		let page = self.pages[index].get_or_insert_with(|| {
			Box::new(Page {
				slots: [const { None }; SLOTS as usize],
				held: 0,
			})
		});
		let old = page.slots[(place % SLOTS) as usize].replace(payload);
		debug_assert!(old.is_none(), "a place holds one packet");
		page.held += 1;
	}

	pub(super) fn take(&mut self, place: u64) -> Option<Bytes> {
		let index = (place / SLOTS).checked_sub(self.start / SLOTS)? as usize;
		let slot = self.pages.get_mut(index)?;
		let page = slot.as_mut()?;
		let payload = page.slots[(place % SLOTS) as usize].take()?;
		page.held -= 1;
		if page.held == 0 {
			*slot = None;
			self.trim();
		}
		Some(payload)
	}

	/// Frees all before `start`.
	pub(super) fn advance(&mut self, start: u64) {
		let gone = (start / SLOTS - self.start / SLOTS) as usize;
		if gone > 0 {
			self.pages.drain(..gone.min(self.pages.len()));
			self.start = start / SLOTS * SLOTS;
		}
		let first = self.start;
		// Nothing is before the first page now, so `take` finds the rest of them there.
		for place in first..start {
			if self.pages.front().is_none_or(Option::is_none) {
				break;
			}
			self.take(place);
		}
		self.start = start;
	}

	/// Frees all from `end` on.
	pub(super) fn truncate(&mut self, end: u64) {
		let keep = (end.div_ceil(SLOTS) - self.start / SLOTS) as usize;
		self.pages.truncate(keep);
		for place in end..end.next_multiple_of(SLOTS) {
			self.take(place);
		}
		self.trim();
	}

	fn trim(&mut self) {
		while self.pages.back().is_some_and(Option::is_none) {
			self.pages.pop_back();
		}
	}

	#[cfg(any(test, feature = "fuzz"))]
	pub(super) fn pages(&self) -> usize {
		self.pages.iter().flatten().count()
	}

	#[cfg(any(test, feature = "fuzz"))]
	pub(super) fn holds(&self, place: u64) -> bool {
		(place / SLOTS)
			.checked_sub(self.start / SLOTS)
			.and_then(|index| self.pages.get(index as usize)?.as_ref())
			.is_some_and(|page| page.slots[(place % SLOTS) as usize].is_some())
	}

	/// How many it holds.
	#[cfg(any(test, feature = "fuzz"))]
	pub(super) fn len(&self) -> usize {
		self.pages.iter().flatten().map(|page| page.held as usize).sum()
	}
}
