use super::SeqNumber;

/// Compress a sorted iterator with one word of lookahead across calls.
pub(super) fn compress_loss_list(iter: impl Iterator<Item = SeqNumber>) -> impl Iterator<Item = u32> {
	use crate::api::LossStep;
	let mut iter = iter.peekable();
	let mut in_range = false;
	std::iter::from_fn(move || {
		loop {
			let current = iter.next()?.0;
			let next = iter.peek().map(|seq| seq.0);
			match crate::api::compress(current, next, in_range) {
				LossStep::Unsorted => panic!("error: {current}!<{}", next.unwrap()),
				LossStep::Skip => continue,
				LossStep::Start(word) => {
					in_range = true;
					return Some(word);
				}
				LossStep::Emit(word) => {
					in_range = false;
					return Some(word);
				}
			}
		}
	})
}

#[cfg(test)]
mod test {
	use super::{super::CompressedLossList, *};

	const ONE: u32 = 1 << 31;

	/// The losses `list` names, each range expanded.
	fn expand(list: &[u32]) -> Vec<SeqNumber> {
		CompressedLossList(list.to_vec())
			.iter_ranges()
			.flat_map(|(first, last)| std::iter::successors(Some(first), move |seq| (*seq < last).then(|| *seq + 1)))
			.collect()
	}

	#[test]
	fn loss_compression_test() {
		macro_rules! test_comp_decomp {
			($x:expr, $y:expr) => {{
				assert_eq!(
					compress_loss_list($x.iter().cloned().map(SeqNumber::new_truncate)).collect::<Vec<_>>(),
					$y.iter().cloned().collect::<Vec<_>>(),
					"Compressed wasn't same as given"
				);
				assert_eq!(
					expand(&$y),
					$x.iter()
						.cloned()
						.map(SeqNumber::new_truncate)
						.collect::<Vec<_>>(),
					"Decompressed not same as given"
				);
			}};
		}

		test_comp_decomp!([13, 14, 15, 16, 17, 18, 19], [13 | ONE, 19]);

		test_comp_decomp!(
			[1, 2, 3, 4, 5, 9, 11, 12, 13, 16, 17],
			[1 | ONE, 5, 9, 11 | ONE, 13, 16 | ONE, 17]
		);

		test_comp_decomp!([15, 16], [15 | ONE, 16]);

		test_comp_decomp!([1_687_761_238, 1_687_761_239], [1_687_761_238 | ONE, 1_687_761_239]);
	}

	#[test]
	#[should_panic(expected = "error: 10!<1")]
	fn invalid_ordering() {
		let _ = compress_loss_list([10, 1].iter().copied().map(SeqNumber::new_truncate)).collect::<Vec<_>>();
	}

	/// A peer's malformed range never panics or runs away: it counts as its start alone.
	#[test]
	fn malformed_ranges() {
		assert_eq!(expand(&[10 | ONE]), [SeqNumber(10)], "unterminated");
		assert_eq!(expand(&[10 | ONE, 10]), [SeqNumber(10)], "empty");
		assert_eq!(expand(&[10 | ONE, 5, 7]), [SeqNumber(10), SeqNumber(7)], "backwards");
	}
}
