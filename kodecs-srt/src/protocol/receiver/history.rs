//! The ACKs a receiver sent, and the round trips that the sender's ACK2s measure. Packets go by
//! their places in the stream, from zero.

use std::time::Duration;

use crate::{Instant, api::Acks};

const LATENCY: Duration = Duration::from_secs(1);
const ROUND_TRIP: Duration = Duration::from_millis(10);

fn window() -> Acks {
	Acks::new(LATENCY.as_nanos())
}

impl Acks {
	fn next_full(&mut self, now: Instant, next: u64) -> Option<u32> {
		self.full(now.nanos(), ROUND_TRIP.as_nanos(), next)
	}

	fn round_trip(&mut self, now: Instant, number: u32) -> Option<Duration> {
		self.answer(now.nanos(), number)
			.map(|us| Duration::from_micros(us.into()))
	}
}

#[test]
fn light_ack() {
	let mut window = window();

	// absent a Full ACK, a Light ACK should be sent every 64 packets
	for i in 0..4 {
		for j in 0..64 {
			assert!(!window.light(j + i * 64));
		}
		assert!(window.light(64 + i * 64));
	}
}

#[test]
fn full_ack() {
	let mut window = window();
	let mut now = Instant::ZERO;

	assert_eq!(window.next_full(now, 0), None);

	// loop enough times to ensure that entries expire (test memory leak)
	for n in 0..100_000 {
		let number = 1 + n;
		assert_eq!(window.next_full(now, u64::from(n) + 1), Some(number));

		now = now.saturating_add(Duration::from_millis(1));
		assert_eq!(window.round_trip(now, number), Some(Duration::from_millis(1)));
	}

	// the buffer should have an upper bound
	assert_ne!(window.first().unwrap().number, 1);

	// ensure that even if the buffer window expires, the number stays monotonic
	now = now.saturating_add(LATENCY + ROUND_TRIP * 2);
	assert_eq!(window.next_full(now, 100_001), Some(100_001));

	assert!(!window.light(100_002));
}

/// A sender that answers no ACK costs no more memory than libsrt's window, however long the
/// latency that its answers could still matter for.
#[test]
fn unanswered_acks_are_bounded() {
	let mut window = Acks::new(Duration::from_secs(3600).as_nanos());
	for n in 1..=5_000 {
		let now = Instant::from_elapsed(n * Duration::from_millis(10));
		assert_eq!(window.next_full(now, n.into()), Some(n));
	}
	assert_eq!(window.len(), 1_024);
	assert_eq!(window.first().unwrap().number, 5_000 - 1_023);
}

/// An ACK2 is measured once, and one older than a `TimeSpan` holds is no sample.
#[test]
fn ack2_samples_once_and_in_range() {
	let start = Instant::ZERO;
	let mut window = window();
	let first = window.next_full(start, 1).unwrap();
	let later = start.saturating_add(Duration::from_secs(1));
	let second = window.next_full(later, 2).unwrap();
	let now = later.saturating_add(Duration::from_millis(5));
	assert_eq!(window.round_trip(now, second), Some(Duration::from_millis(5)));
	assert_eq!(window.round_trip(now, second), None, "a duplicate");
	assert_eq!(window.round_trip(now, first), None, "older than one measured");

	let third = window.next_full(now, 3).unwrap();
	let hour = now.saturating_add(Duration::from_secs(3600));
	assert_eq!(window.round_trip(hour, third), None);
}

#[test]
fn full_ack_retransmit() {
	let mut window = window();

	// first Full ACK
	let mut now = Instant::ZERO;
	window.next_full(now, 1);

	// only retransmit Full ACK after it's clear that the sender had enough time to respond
	now = now.saturating_add(ROUND_TRIP);
	assert_eq!(window.next_full(now, 1), None);
	now = now.saturating_add(ROUND_TRIP * 2);
	assert_eq!(window.next_full(now, 1), Some(2));

	assert!(!window.light(1));
}
