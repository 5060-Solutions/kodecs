#![forbid(unsafe_code)]

mod support;
use std::path::Path;
use support::{auth_challenge, rtsp_response, sdp};

#[test]
fn seeds() {
	assert!(rtsp_response(
		b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 24\r\n\r\nv=0\r\nm=audio 0 RTP/AVP 0"
	));
	assert!(sdp(b"v=0\nm=audio 0 RTP/AVP 96\na=rtpmap:96 opus/48000/2\n"));
	assert!(auth_challenge(br#"Digest realm="r", nonce="n", qop="auth, auth-int""#));
	assert!(!auth_challenge(b"Digest realm=\"truncated"));
	assert!(!sdp(b"v=0\nm="));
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
			name => panic!("unknown target {name}"),
		};
		for file in dir.path().read_dir().unwrap() {
			let path = file.unwrap().path();
			println!("replaying {}", path.display());
			target(&std::fs::read(path).unwrap());
		}
	}
}
