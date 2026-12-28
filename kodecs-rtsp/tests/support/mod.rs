//! The stable regression suite and the nightly shims run the same input.
use kodecs_rtsp::{Credentials, Description, Session};
use std::time::Duration;

const URL: &str = "rtsp://camera/live";
const NOW: Duration = Duration::ZERO;

pub fn rtsp_response(mut data: &[u8]) -> bool {
	let credentials = Credentials::new("user", "password", "test-only").unwrap();
	let mut s = Session::new(URL, Some(credentials)).unwrap();
	while !data.is_empty() {
		if s.transmit(NOW).is_err() {
			return false;
		}
		let before = data.len();
		if s.receive(NOW, &mut data).is_err() {
			return false;
		}
		assert!(data.len() < before);
	}
	s.finish().is_ok()
}

pub fn sdp(data: &[u8]) -> bool {
	Description::parse(URL, data).is_ok()
}

pub fn auth_challenge(data: &[u8]) -> bool {
	// Use a real 401 to reach the same challenge selection and header writer as a client.
	if data.len() > u16::MAX as usize {
		return false;
	}
	let credentials = Credentials::new("user", "password", "test-only").unwrap();
	let mut s = Session::new(URL, Some(credentials)).unwrap();
	s.transmit(NOW).unwrap().unwrap();
	let challenge = [
		b"RTSP/1.0 401 Unauthorized\r\nCSeq: 1\r\nWWW-Authenticate: ".as_slice(),
		data,
		b"\r\n\r\n",
	]
	.concat();
	s.receive(NOW, &mut challenge.as_slice()).is_ok() && s.transmit(NOW).unwrap().is_some()
}
