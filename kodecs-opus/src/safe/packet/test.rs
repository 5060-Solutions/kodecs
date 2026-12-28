use super::*;

#[test]
fn self_delimited_streams_leave_the_next_toc_unread() {
	for (packet, start, sizes) in [
		(&[0, 2, 11, 12][..], 2, &[2][..]),
		(&[1, 1, 11, 12], 2, &[1, 1]),
		(&[2, 0, 1, 12], 3, &[0, 1]),
		(&[3, 0x42, 2, 1, 11, 12, 21, 22], 4, &[1, 1]),
		(&[3, 0xc2, 2, 1, 0, 11, 21, 22], 5, &[1, 0]),
	] {
		let next = [0xf8, 99];
		let data = [packet, &next].concat();
		let parsed = api::parse(&data, true).unwrap();
		assert_eq!(parsed.start, start);
		assert_eq!(parsed.sizes[..parsed.count], *sizes);
		assert_eq!(&data[parsed.consumed..], next);
		assert!(api::parse(&packet[..packet.len() - 1], true).is_none());
	}
}

#[test]
fn vbr_frame_sizes_keep_each_prefix_length() {
	let packet = [&[2, 1][..], &[0; 1][..], &[0; 100][..]].concat();
	assert_eq!(frame_sizes(&packet).unwrap(), [1, 100]);
}
