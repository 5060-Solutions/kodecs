use super::*;
use crate::drive::Replies;
use crate::messages::MessagePayload;

const NOW: RtmpTimestamp = RtmpTimestamp { value: 3 };

fn sent(replies: &mut Replies, bytes: Option<Vec<u8>>) -> Vec<RtmpMessage> {
	replies.receive(&bytes.unwrap_or_default());
	replies.messages.drain(..).map(|(_, _, message)| message).collect()
}

/// Set Peer Bandwidth (RTMP 5.4.5) is answered with the window it implies when that differs
/// from the window last announced. Soft limits only lower the limit, and Dynamic ones apply
/// only over a Hard one.
#[test]
fn a_bandwidth_limit_announces_changed_windows() {
	use crate::messages::PeerBandwidthLimitType::{Dynamic, Hard, Soft};
	let mut connection = Connection::default();
	let mut replies = Replies::default();
	let configured = connection.window_acknowledgement(2500, NOW, false).unwrap();
	sent(&mut replies, Some(configured));
	// Each limit and the window it announces.
	for (size, limit_type, announced) in [
		(1000, Dynamic, None),
		(2500, Soft, None),
		(1000, Hard, Some(1000)),
		(1000, Hard, None),
		(5000, Soft, None),
		(500, Soft, Some(500)),
		(800, Dynamic, None),
		(900, Hard, Some(900)),
		(700, Dynamic, Some(700)),
	] {
		let case = format!("{size} {limit_type:?}");
		let limit = RtmpMessage::SetPeerBandwidth { size, limit_type };
		let answer = connection.control(limit.control().unwrap(), NOW).unwrap();
		let expected: Vec<_> = announced
			.map(|size| RtmpMessage::WindowAcknowledgement { size })
			.into_iter()
			.collect();
		assert_eq!(sent(&mut replies, answer), expected, "{case}");
	}
}

/// A peer's maximal window is reached past 2^32 bytes received, and the acknowledgement carries
/// the cumulative count modulo 2^32.
#[test]
fn a_maximal_window_acknowledges_the_cumulative_count() {
	let mut connection = Connection::default();
	connection.control(Control::Window(8), NOW).unwrap();
	connection.flow.receive(8);
	assert_eq!(connection.flow.acknowledge(), Some(8));
	connection.flow.receive(u32::MAX - 1);
	assert_eq!(connection.control(Control::Window(u32::MAX), NOW).unwrap(), None);
	assert_eq!(connection.acknowledge(NOW).unwrap(), None);
	connection.flow.receive(1);
	let mut replies = Replies::default();
	replies.receive(&connection.acknowledge(NOW).unwrap().expect("the window is due"));
	assert_eq!(replies.acks, [7]);
	assert_eq!(connection.acknowledge(NOW).unwrap(), None);
}

/// A zero window would acknowledge every read, so it disables them.
#[test]
fn a_zero_window_acknowledges_nothing() {
	let mut connection = Connection::default();
	for (size, acknowledged) in [(1, true), (0, false)] {
		connection.control(Control::Window(size), NOW).unwrap();
		connection.flow.receive(100);
		assert_eq!(connection.acknowledge(NOW).unwrap().is_some(), acknowledged);
	}
}

/// An abort drops the message its chunk stream was receiving, and no other.
#[test]
fn an_abort_drops_only_the_named_message() {
	let mut peer = ChunkSerializer::default();
	let mut payload = |type_id, byte| {
		let payload = MessagePayload {
			timestamp: NOW,
			type_id,
			message_stream_id: 1,
			data: vec![byte; 200].into(),
		};
		(peer.serialize(&payload, true).unwrap(), payload)
	};
	let (dropped, _) = payload(9, 0xa1);
	let (kept, kept_payload) = payload(8, 0xb2);
	let (replacement, replacement_payload) = payload(9, 0xc3);
	// Each message's full header and first 128-byte chunk.
	let first = 12 + 128;

	let mut connection = Connection::default();
	for bytes in [&dropped[..first], &kept[..first]] {
		assert_eq!(connection.deserializer.get_next_message(bytes).unwrap(), None);
	}
	// The low six bits of a chunk's first byte name its chunk stream.
	let stream_id = u32::from(dropped[0] & 0x3f);
	assert_eq!(connection.control(Control::Abort(stream_id), NOW).unwrap(), None);
	for (bytes, payload) in [(&replacement[..], replacement_payload), (&kept[first..], kept_payload)] {
		assert_eq!(connection.deserializer.get_next_message(bytes).unwrap(), Some(payload));
	}
}
