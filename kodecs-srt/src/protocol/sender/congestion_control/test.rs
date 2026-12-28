use super::*;

#[test]
fn a_gigabit_paces_the_sender() {
	let ms = Duration::from_millis;
	let start = Instant::ZERO;
	let mut control = SenderCongestionControl::new();

	// initialize statistics
	control.on_input(start, PacketCount(0), ByteCount(0));

	for n in 1..100 {
		control.on_input(start.saturating_add(ms(n)), PacketCount(2), ByteCount(2_000));
	}
	let snd_period = control.on_input(start.saturating_add(ms(1001)), PacketCount(0), ByteCount(0));

	assert_eq!(snd_period, Some(Duration::from_micros(8)));
}

/// The ceiling rounds down to whole microseconds, but never to none.
#[test]
fn a_period_is_at_least_a_microsecond() {
	let us = Duration::from_micros;
	for (size, period) in [(0, us(1)), (124, us(1)), (250, us(2)), (1316, us(10))] {
		assert_eq!(SenderCongestionControl::period(PacketSize(size)), period);
	}
	let longest = SenderCongestionControl::period(PacketSize(u64::MAX));
	assert_eq!(longest, us(u64::MAX / 125_000_000), "saturated");
}
