#![forbid(unsafe_code)]

mod support;
use std::path::Path;
use support::{auth_challenge, rtcp, rtp, rtp_aac, rtp_h264, rtp_h265, rtp_opus, rtsp_response, sdp};

#[test]
fn seeds() {
	assert!(rtsp_response(
		b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 24\r\n\r\nv=0\r\nm=audio 0 RTP/AVP 0"
	));
	assert!(sdp(b"v=0\nm=audio 0 RTP/AVP 96\na=rtpmap:96 opus/48000/2\n"));
	assert!(auth_challenge(br#"Digest realm="r", nonce="n", qop="auth, auth-int""#));
	assert!(!auth_challenge(b"Digest realm=\"truncated"));
	assert!(!sdp(b"v=0\nm="));
	assert!(rtp(&[128, 96, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0xf8]));
	assert!(rtcp(&[
		128, 200, 0, 6, 0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0
	]));
	assert!(rtp_h264(&[0, 3, 124, 133, 129, 1, 3, 124, 69, 2]));
	assert!(rtp_h265(&[0, 4, 98, 1, 147, 135, 1, 4, 98, 1, 83, 4]));
	assert!(rtp_aac(&[1, 5, 0, 16, 0, 8, 4]));
	assert!(rtp_opus(&[1, 3, 0xf8, 0xff, 0xfe]));
	assert!(!rtsp_response(b"$\x00\xff\xff"));
}

#[test]
fn regressions() {
	let root = Path::new("fuzz/regressions");
	if !root.try_exists().unwrap() {
		return;
	}
	for dir in root.read_dir().unwrap() {
		let dir = dir.unwrap();
		let target = match dir.file_name().to_str().unwrap() {
			"rtsp_response" => rtsp_response,
			"auth_challenge" => auth_challenge,
			"sdp" => sdp,
			"rtp" => rtp,
			"rtcp" => rtcp,
			"rtp_h264" => rtp_h264,
			"rtp_h265" => rtp_h265,
			"rtp_aac" => rtp_aac,
			"rtp_opus" => rtp_opus,
			name => panic!("unknown target {name}"),
		};
		for file in dir.path().read_dir().unwrap() {
			let path = file.unwrap().path();
			println!("replaying {}", path.display());
			target(&std::fs::read(path).unwrap());
		}
	}
}
