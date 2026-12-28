use super::*;
use crate::{Error, Limit};

#[test]
fn handshake_input_is_bounded() {
	let mut io = Io::server([0; 32]);
	let input = vec![0; MAX_INPUT_BYTES + 1];
	assert!(matches!(io.read(&input), Err(Error::Limit(Limit::UndecodedInput))));
	assert!(io.wants_read());
}
