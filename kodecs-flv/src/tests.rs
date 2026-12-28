use super::*;

#[test]
fn mixed_codecs() {
	let bytes = b"\x96\x21avc1\x03\0\0\x05\xff\xff\xffabav01\x07\0\0\x01c";
	let tracks = Tracks::parse(true, bytes).unwrap();
	let h = tracks.header();
	assert_eq!(h.media, Media::Video(1));
	assert_eq!(h.packet, Packet::CodedFrames);
	assert_eq!(
		tracks.clone().collect::<Vec<_>>(),
		[
			Track {
				id: 3,
				codec: *b"avc1",
				composition_time: -1,
				payload: b"ab"
			},
			Track {
				id: 7,
				codec: *b"av01",
				composition_time: 0,
				payload: b"c"
			},
		]
	);
	assert_eq!(h.encode(tracks).unwrap(), bytes);
}

#[test]
fn framing_round_trip_and_incremental_chunks() {
	let mut bytes = Vec::new();
	Header {
		audio: true,
		video: true,
		extension: &[],
	}
	.write(&mut bytes)
	.unwrap();
	Tag {
		kind: 9,
		timestamp: u32::MAX,
		body: b"frame",
	}
	.write(&mut bytes)
	.unwrap();
	Tag {
		kind: 8,
		timestamp: 7,
		body: b"audio",
	}
	.write(&mut bytes)
	.unwrap();

	let mut pending = Vec::new();
	let mut header_read = false;
	let mut tags = Vec::new();
	for chunk in bytes.chunks(2) {
		pending.extend_from_slice(chunk);
		if !header_read {
			let mut cursor = pending.as_slice();
			match Header::read(&mut cursor) {
				Ok(_value) => {
					header_read = true;
					pending = cursor.to_vec();
				}
				Err(Error::Short) => continue,
				Err(error) => panic!("{error}"),
			}
		}
		loop {
			let mut cursor = pending.as_slice();
			match Tag::read(&mut cursor) {
				Ok(tag) => {
					tags.push((tag.kind, tag.timestamp, tag.body.to_vec()));
					pending = cursor.to_vec();
				}
				Err(Error::Short) => break,
				Err(error) => panic!("{error}"),
			}
		}
	}
	assert!(header_read);
	assert_eq!(tags, [(9, u32::MAX, b"frame".to_vec()), (8, 7, b"audio".to_vec())]);
	assert!(pending.is_empty());
}

#[test]
fn script_round_trip_rejects_malformed_arguments() {
	let script = Script {
		name: b"onMetaData",
		argument: &[0, 0, 0, 0, 0, 0, 0, 0, 0],
	};
	let bytes = script.encode().unwrap();
	assert_eq!(Script::parse(&bytes).unwrap(), script);
	assert!(Script::parse(&bytes[..bytes.len() - 1]).is_err());
}

#[test]
fn script_set_data_frame_round_trip() {
	let argument = b"\x02\x00\x0aonMetaData\0\0\0\0\0\0\0\0\0";
	let script = Script {
		name: b"@setDataFrame",
		argument,
	};
	let bytes = script.encode().unwrap();
	assert_eq!(Script::parse(&bytes).unwrap(), script);
	let malformed = b"\x02\0\x0d@setDataFrame\x02\0\x03bad\0";
	assert!(Script::parse(malformed).is_err());
}

#[test]
fn wire_vectors_and_bounded_chunk_round_trips() {
	let mut header = Vec::new();
	Header {
		audio: true,
		video: true,
		extension: &[],
	}
	.write(&mut header)
	.unwrap();
	assert_eq!(header, b"FLV\x01\x05\0\0\0\x09\0\0\0\0");

	let expected = b"\x09\0\0\x03\x02\x03\x04\x01\0\0\0\x01\x02\x03\0\0\0\x0e";
	let tag = Tag {
		kind: 9,
		timestamp: 0x01_02_03_04,
		body: &[1, 2, 3],
	};
	let mut wire = Vec::new();
	tag.write(&mut wire).unwrap();
	assert_eq!(wire, expected);
	let mut cursor = wire.as_slice();
	assert_eq!(Tag::read(&mut cursor).unwrap(), tag);
	assert!(cursor.is_empty());

	for &size in &[0, 1, 7, 255, 4096] {
		let body = vec![0xa5; size];
		for timestamp in [0, 1, 0x00ff_ffff, 0x0102_0304, u32::MAX] {
			let tag = Tag {
				kind: 8,
				timestamp,
				body: &body,
			};
			let mut bytes = Vec::new();
			tag.write(&mut bytes).unwrap();
			let mut cursor = bytes.as_slice();
			assert_eq!(Tag::read(&mut cursor).unwrap(), tag);
			assert!(cursor.is_empty());
		}
	}
}

#[test]
fn incomplete_reads_are_transactional() {
	let mut header = b"FLV\x01\x05\0\0\0\x09".as_slice();
	assert_eq!(Header::read(&mut header), Err(Error::Short));
	assert_eq!(header, b"FLV\x01\x05\0\0\0\x09");
	let mut tag = b"\x09\0\0\0\0\0\0\0\0\0\0".as_slice();
	assert_eq!(Tag::read(&mut tag), Err(Error::Short));
	assert_eq!(tag.len(), 11);
}

#[test]
fn generated_tags_preserve_bytes_and_cursors() {
	let mut seed = 0x117a_9e37_u32;
	let mut next = || {
		seed ^= seed << 13;
		seed ^= seed >> 17;
		seed ^= seed << 5;
		seed
	};
	for _ in 0..256 {
		let payload = (0..next() % 2048).map(|_| next() as u8).collect::<Vec<_>>();
		let expected = Tag {
			kind: [8, 9, 18][next() as usize % 3],
			timestamp: next(),
			body: &payload,
		};
		let mut bytes = Vec::new();
		expected.write(&mut bytes).unwrap();
		let size = payload.len() as u32;
		assert_eq!(&bytes[1..4], &size.to_be_bytes()[1..]);
		assert_eq!(&bytes[4..8], &expected.timestamp.rotate_left(8).to_be_bytes());
		assert_eq!(&bytes[11 + payload.len()..], &(11 + size).to_be_bytes());
		let mut end = 0;
		while end < bytes.len() {
			let mut cursor = &bytes[..end];
			assert_eq!(Tag::read(&mut cursor), Err(Error::Short));
			assert_eq!(cursor, &bytes[..end]);
			end += 1 + next() as usize % 97;
		}
		bytes.extend_from_slice(b"suffix");
		let mut cursor = bytes.as_slice();
		assert_eq!(Tag::read(&mut cursor).unwrap(), expected);
		assert_eq!(cursor, b"suffix");
	}
}

#[test]
fn complete_files_are_limited_per_tag() {
	let mut bytes = Vec::new();
	let header = Header {
		audio: true,
		video: false,
		extension: b"ext",
	};
	header.write(&mut bytes).unwrap();
	let chunk = vec![7; 1 << 20];
	let tag = Tag {
		kind: 8,
		timestamp: 9,
		body: &chunk,
	};
	for _ in 0..17 {
		tag.write(&mut bytes).unwrap();
	}
	let mut input = bytes.as_slice();
	assert_eq!(Header::read(&mut input).unwrap(), header);
	for _ in 0..17 {
		assert_eq!(Tag::read(&mut input).unwrap(), tag);
	}
	assert!(input.is_empty());
	assert_eq!(api::write_tag(8, 0, 0x100_0000), Err(api::Error::TooLarge));
}

#[test]
fn malformed_framing_keeps_prior_records() {
	let h = b"FLV\x01\x05\0\0\0\x0ax\0\0\0\0";
	for end in 0..h.len() {
		let mut input = &h[..end];
		assert_eq!(Header::read(&mut input), Err(Error::Short));
		assert_eq!(input, &h[..end]);
	}
	for (pos, value, error) in [
		(0, 0, Error::Header),
		(3, 2, Error::Header),
		(4, 7, Error::Header),
		(8, 8, Error::Header),
		(13, 1, Error::PreviousSize),
	] {
		let mut invalid = *h;
		invalid[pos] = value;
		assert_eq!(Header::read(&mut invalid.as_slice()), Err(error));
	}
	let tag = Tag {
		kind: 9,
		timestamp: 0,
		body: b"x",
	};
	let mut bytes = Vec::new();
	tag.write(&mut bytes).unwrap();
	let n = bytes.len();
	for (pos, value, error) in [(0, 15, Error::Tag), (8, 1, Error::Tag), (n - 1, 0, Error::PreviousSize)] {
		bytes.truncate(n);
		tag.write(&mut bytes).unwrap();
		bytes[n + pos] = value;
		let mut input = bytes.as_slice();
		assert_eq!(Tag::read(&mut input).unwrap(), tag);
		assert_eq!(Tag::read(&mut input), Err(error));
		assert_eq!(input, &bytes[n..]);
	}
	let original = bytes.clone();
	assert_eq!(Tag { kind: 15, ..tag }.write(&mut bytes), Err(Error::Tag));
	assert_eq!(bytes, original);
}

type BodyCase<'a> = (Media, Layout, Packet, &'a [u8], &'a [u8]);

#[test]
fn bare_body_layouts_and_configuration() {
	let cases: &[BodyCase<'_>] = &[
		(
			Media::Audio,
			Layout::Legacy(15),
			Packet::SequenceStart,
			b"\xaf\0\x12\x10",
			b"\x12\x10",
		),
		(
			Media::Audio,
			Layout::Legacy(11),
			Packet::CodedFrames,
			b"\x2b\xff\xfa",
			b"\xff\xfa",
		),
		(
			Media::Video(1),
			Layout::Legacy(0),
			Packet::SequenceStart,
			b"\x17\0\0\0\0avcC",
			b"avcC",
		),
		(
			Media::Video(1),
			Layout::Single,
			Packet::SequenceStart,
			b"\x90av01\x81\0\x0c\0",
			b"\x81\0\x0c\0",
		),
		(
			Media::Video(2),
			Layout::Single,
			Packet::CodedFramesX,
			b"\xa3hvc1frame",
			b"frame",
		),
		(
			Media::Audio,
			Layout::OneTrack,
			Packet::SequenceStart,
			b"\x95\0Opus\x07OpusHead",
			b"OpusHead",
		),
		(
			Media::Audio,
			Layout::ManyTracks,
			Packet::CodedFrames,
			b"\x95\x11Opus\x05\0\0\x01x\x06\0\0\x01y",
			b"x",
		),
	];
	for &(media, layout, packet, bytes, payload) in cases {
		let tracks = Tracks::parse(media != Media::Audio, bytes).unwrap();
		let h = tracks.header();
		assert_eq!((h.media, h.layout, h.packet), (media, layout, packet));
		assert_eq!(tracks.clone().next().unwrap().payload, payload);
		assert_eq!(h.encode(tracks).unwrap(), bytes);
	}
}

#[test]
fn offsets_are_signed_and_per_record() {
	let wire = b"\xa6\x11hvc1\x08\0\0\x04\x80\0\0a\x09\0\0\x04\x7f\xff\xffb";
	let mut tracks = Tracks::parse(true, wire).unwrap();
	let h = tracks.header();
	assert_eq!(h.media, Media::Video(2));
	assert_eq!(h.encode(tracks.clone()).unwrap(), wire);
	let first = tracks.next().unwrap();
	let last = tracks.next().unwrap();
	assert_eq!(
		(first.id, first.composition_time, first.payload),
		(8, -8388608, b"a".as_slice())
	);
	assert_eq!(
		(last.id, last.composition_time, last.payload),
		(9, 8388607, b"b".as_slice())
	);
	for offset in [-8388609, 8388608] {
		assert_eq!(
			h.encode([Track {
				composition_time: offset,
				..first
			}]),
			Err(Error::CompositionTime)
		);
	}
	let truncated = b"\x96\x11hvc1\x08\0\0\x03\0\0\0\x09\0\0\x02\0\0";
	assert!(matches!(Tracks::parse(true, truncated), Err(Error::Short)));
}

#[test]
fn reject_invalid_media() {
	for (video, bytes, error) in [
		(true, b"\x12".as_slice(), Error::UnsupportedCodec),
		(false, b"\xb0", Error::UnsupportedCodec),
		(false, b"\xaf\x04x", Error::Packet),
		(false, b"\x97\x02\x00\x00\x00\x01Opus", Error::Packet),
		(true, b"\x97\x02\x00\x00\x00\x01hvc1", Error::Packet),
		(true, b"\x17\0\0\0\x01", Error::CompositionTime),
		(true, b"\x91hvc1\x00\x00", Error::Short),
		(true, b"\x96\x30av01x", Error::Packet),
	] {
		assert_eq!(Tracks::parse(video, bytes).unwrap_err(), error);
	}
	let tracks = Tracks::parse(true, b"\x17\x01\xff\xff\xfeX").unwrap();
	let h = tracks.header();
	let t = tracks.clone().next().unwrap();
	assert_eq!(t.composition_time, -2);
	assert_eq!(t.payload, b"X");
	assert_eq!(h.encode(tracks).unwrap(), b"\x17\x01\xff\xff\xfeX");
	assert_eq!(h.encode([t, t]), Err(Error::Packet));
	assert_eq!(h.encode([]), Err(Error::Packet));
}

#[test]
fn nested_script_values_are_bounded_and_complete() {
	let data = b"\x02\0\x0aonMetaData\x08\0\0\0\0\0\x01k\x0a\0\0\0\x02\x05\x03\0\0\x09\0\0\x09";
	assert_eq!(Script::parse(data).unwrap().encode().unwrap(), data);
	for end in 0..data.len() {
		assert!(Script::parse(&data[..end]).is_err());
	}
	let mut nested = vec![3];
	for _ in 1..16 {
		nested.extend_from_slice(b"\0\x01k\x03");
	}
	nested.extend_from_slice(&[0, 0, 9].repeat(16));
	assert!(
		Script {
			name: b"event",
			argument: &nested
		}
		.encode()
		.is_ok()
	);
	let deep = [b"\x03\0\x01k".as_slice(), &nested, &[0, 0, 9]].concat();
	for arg in [
		deep.as_slice(),
		&[5, 5],
		&[12, 255, 255, 255, 255],
		&[9],
		&[10, 0, 0, 0, 2, 5],
	] {
		assert!(
			Script {
				name: b"event",
				argument: arg
			}
			.encode()
			.is_err()
		);
	}
}

/// Tags written by FFmpeg 9.0.2 `-c:v libx265 -color_primaries bt2020 -color_trc
/// smpte2084 -colorspace bt2020nc` and by plain SDR `-c:v libaom-av1`.
#[test]
fn ffmpeg_metadata_tags_round_trip() {
	let hevc = b"\x09\0\0\x43\0\0\0\0\0\0\0\xd4hvc1\x02\0\x09colorInfo\x03\0\x0bcolorConfig\x03\0\x12matrixCoefficients\0\x40\x22\0\0\0\0\0\0\0\0\x09\0\0\x09\0\0\0\x4e";
	let av1 =
		b"\x09\0\0\x26\0\0\0\0\0\0\0\xd4av01\x02\0\x09colorInfo\x03\0\x0bcolorConfig\x03\0\0\x09\0\0\x09\0\0\0\x31";
	for (wire, codec) in [(hevc.as_slice(), *b"hvc1"), (av1, *b"av01")] {
		let mut input = wire;
		let tag = Tag::read(&mut input).unwrap();
		assert!(input.is_empty());
		let tracks = Tracks::parse(true, tag.body).unwrap();
		let h = tracks.header();
		assert_eq!(
			h,
			MediaHeader {
				media: Media::Video(5),
				layout: Layout::Single,
				packet: Packet::Metadata,
				codec
			}
		);
		let track = tracks.clone().next().unwrap();
		assert_eq!((track.composition_time, track.payload), (0, &tag.body[5..]));
		assert_eq!(Script::parse(track.payload).unwrap().name, b"colorInfo");
		let body = h.encode(tracks).unwrap();
		let mut out = Vec::new();
		Tag { body: &body, ..tag }.write(&mut out).unwrap();
		assert_eq!(out, wire);
	}
}

#[test]
fn frame_type_is_ignored_only_for_metadata() {
	// Every video FrameType and PacketType, as a single track and as OneTrack.
	for frame in 0..8 {
		for packet in 0..6 {
			let single = [&[0x80 | (frame << 4) | packet], b"hvc1\0\0\0x".as_slice()].concat();
			let one = [&[0x86 | (frame << 4), packet], b"hvc1\x07\0\0\0x".as_slice()].concat();
			for wire in [single, one] {
				let parsed = Tracks::parse(true, &wire);
				if packet == 4 || (1..5).contains(&frame) {
					let tracks = parsed.unwrap();
					let h = tracks.header();
					assert_eq!(h.media, Media::Video(frame));
					assert_eq!(h.encode(tracks).unwrap(), wire);
				} else {
					assert_eq!(parsed.unwrap_err(), Error::Packet);
				}
			}
		}
	}
	let many = b"\xd6\x14hvc1\x01\0\0\x01a\x02\0\0\x01b";
	let tracks = Tracks::parse(true, many).unwrap();
	let h = tracks.header();
	assert_eq!((h.media, h.packet), (Media::Video(5), Packet::Metadata));
	assert_eq!(tracks.clone().map(|t| t.id).collect::<Vec<_>>(), [1, 2]);
	assert_eq!(h.encode(tracks.clone()).unwrap(), many);
	let invalid = MediaHeader {
		media: Media::Video(8),
		..h
	};
	assert_eq!(invalid.encode(tracks), Err(Error::Packet));
	// A legacy command frame has no FourCC or metadata packet.
	assert_eq!(Tracks::parse(true, b"\x57\x04").unwrap_err(), Error::Packet);
}

#[test]
fn vvc_coded_frames_have_composition_time() {
	let cases: [(&[u8], u8, i32); 3] = [
		(b"\x91vvc1\0\x01\x90ab", 0, 400),
		(b"\xa6\x01vvc1\x03\xff\xff\xfeab", 3, -2),
		(b"\xa3vvc1ab", 0, 0),
	];
	for (wire, id, composition_time) in cases {
		let tracks = Tracks::parse(true, wire).unwrap();
		assert_eq!(
			tracks.clone().collect::<Vec<_>>(),
			[Track {
				id,
				codec: *b"vvc1",
				composition_time,
				payload: b"ab"
			}]
		);
		assert_eq!(tracks.header().encode(tracks).unwrap(), wire);
	}
	assert_eq!(Tracks::parse(true, b"\x91vvc1\0\0").unwrap_err(), Error::Short);
}
