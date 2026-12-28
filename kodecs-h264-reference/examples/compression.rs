//! Prints each encoder's BD-rate against x264 `medium` on one thread (`lineup::ANCHOR`), on
//! every raw source, by PSNR, SSIM, and VMAF: `just compression`.
//!
//! `just compression [mode] [source]` prints only the mode named as the tables are (`live`,
//! `live-qp`, or `intra`) and the sources whose names start with `source`, such as `camera`.
//!
//! `just compression speed [source] [threads]` instead prints how long kodecs-h264 takes a picture
//! at live bitrates, with the quality it reaches, on one thread or each of the comma-separated
//! counts given, such as `1,2,4,8`.
//!
//! `--json` or `--markdown` instead prints every row once all are measured, with stream hashes.
//!
//! Live streams use each source's bitrate ladder. The fixed-QP tables compare streams with P
//! pictures and streams with every picture intra. FFmpeg decodes each stream for scoring.
//! A negative BD-rate spends fewer bits than the anchor for the same quality.
//! Encoders on one thread code the same streams on any host, so the tables are
//! deterministic per build; x264's sliced threads run on every core, whose slices cost the
//! compression they report.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::{NonZeroU32, NonZeroUsize};
use std::time::{Duration, Instant};

use kodecs_h264::encode::{Config, Profile, Rate};
use kodecs_h264_harness::metrics::{self, Point};
use kodecs_h264_harness::source::{self, Frame, Source};
use kodecs_h264_harness::{Encoder, encode, kodecs};
use kodecs_h264_reference::lineup::{self, ANCHOR, Codec, Mode, PROFILES, Threads};
use kodecs_h264_reference::{ffmpeg::Ffmpeg, vmaf};

/// A curve's points by PSNR, SSIM in dB, and VMAF.
struct Curve {
	psnr: Vec<Point>,
	ssim: Vec<Point>,
	vmaf: Vec<Point>,
	/// A stable digest of all encoded rungs, useful for comparing reports.
	stream_hash: u64,
}

#[derive(Debug)]
struct RateRow {
	mode: String,
	source: String,
	codec: String,
	threads: String,
	psnr_percent: Option<f64>,
	ssim_percent: Option<f64>,
	vmaf_percent: Option<f64>,
	stream_hash: u64,
}

#[derive(Debug)]
struct SpeedRow {
	codec: String,
	source: String,
	threads: usize,
	mean_ms: f64,
	median_ms: f64,
	max_ms: f64,
	idr_ms: f64,
	bitrate_kbit: f64,
	psnr: f64,
	stream_hash: u64,
}

/// Encodes `source` at every rung of `mode`, a rung a thread, and scores each stream.
fn curve(codec: Codec, mode: Mode, source: &Source, threads: Threads) -> Curve {
	let seconds = source.frames.len() as f64 * f64::from(source.fps.1) / f64::from(source.fps.0);
	let rungs: Vec<(f64, metrics::Quality, f64, u64)> = std::thread::scope(|scope| {
		let rungs: Vec<_> = mode
			.rungs(source)
			.into_iter()
			.map(|rate| {
				scope.spawn(move || {
					let settings = lineup::settings(source, mode, rate, threads);
					let mut encoder = codec.open(&settings).expect("encoder opens");
					let encoded =
						encode::encode(encoder.as_mut(), source.frames.iter().map(|f| (f, false))).expect("encodes");
					let decoded = encode::decode(&encoded, &mut Ffmpeg::new().expect("FFmpeg opens")).expect("decodes");
					let quality = metrics::quality(&source.frames, &decoded);
					let vmaf = vmaf::score(&source.frames, &decoded, 1).expect("VMAF scores");
					let mut hash = DefaultHasher::new();
					encoded.stream.hash(&mut hash);
					(
						encoded.stream.len() as f64 * 8.0 / seconds,
						quality,
						vmaf,
						hash.finish(),
					)
				})
			})
			.collect();
		rungs
			.into_iter()
			.map(|rung| rung.join().expect("a rung encodes"))
			.collect()
	});
	let mut stream_hash = DefaultHasher::new();
	for rung in &rungs {
		rung.3.hash(&mut stream_hash);
	}
	let points = |quality: fn(&(f64, metrics::Quality, f64, u64)) -> f64| {
		rungs
			.iter()
			.map(|rung| Point {
				rate: rung.0,
				quality: quality(rung),
			})
			.collect()
	};
	Curve {
		psnr: points(|rung| rung.1.psnr),
		ssim: points(|rung| rung.1.ssim_db()),
		vmaf: points(|rung| rung.2),
		stream_hash: stream_hash.finish(),
	}
}

/// Times a picture's encode over this many passes and keeps its fastest: the stream is the same
/// each time, so whatever a slower pass adds is the host's.
const PASSES: usize = 3;

/// Measures kodecs-h264's time a picture on `source` in `profile` at a variable bitrate and on `threads` threads,
/// with a second IDR picture halfway, and the bitrate and PSNR it reaches.
fn speed(source: &Source, profile: Profile, bitrate: u32, threads: NonZeroUsize) -> SpeedRow {
	let frame = &source.frames[0];
	let mut config = Config::new(frame.width as u32, frame.height as u32, source.fps);
	config.rate = Rate::Variable {
		bitrate: NonZeroU32::new(bitrate).expect("a positive bitrate"),
	};
	config.threads = threads;
	config.profile = profile;
	let key = source.frames.len() / 2;
	let mut fastest = vec![Duration::MAX; source.frames.len()];
	let mut stream = Vec::new();
	let mut decoded = Vec::new();
	for _ in 0..PASSES {
		let mut encoder = kodecs::Encoder::with_config(config).expect("encoder opens");
		stream.clear();
		decoded.clear();
		for (id, (frame, fastest)) in source.frames.iter().zip(&mut fastest).enumerate() {
			let picture = frame.picture(id as u64);
			let start = Instant::now();
			encoder.send(&picture, id == key).expect("encodes");
			*fastest = start.elapsed().min(*fastest);
			let chunk = encoder.receive().expect("encodes").expect("an access unit a frame");
			stream.extend_from_slice(chunk.data);
			decoded.push(Frame::copy(&chunk.reconstruction.expect("a reconstruction")));
		}
	}
	let ms = |time: Duration| 1000.0 * time.as_secs_f64();
	let idr = ms(fastest[0] + fastest[key]) / 2.0;
	let mut p: Vec<_> = (1..fastest.len())
		.filter(|&id| id != key)
		.map(|id| ms(fastest[id]))
		.collect();
	p.sort_by(f64::total_cmp);
	let seconds = source.frames.len() as f64 * f64::from(source.fps.1) / f64::from(source.fps.0);
	// Tells whether two builds wrote the same stream.
	let mut hash = DefaultHasher::new();
	stream.hash(&mut hash);
	SpeedRow {
		codec: Codec::Kodecs(profile).to_string(),
		source: format!("{}/{}k", source.name, bitrate / 1000),
		threads: threads.get(),
		mean_ms: p.iter().sum::<f64>() / p.len() as f64,
		median_ms: p[p.len() / 2],
		max_ms: p[p.len() - 1],
		idr_ms: idr,
		bitrate_kbit: 8.0 * stream.len() as f64 / seconds / 1000.0,
		psnr: metrics::quality(&source.frames, &decoded).psnr,
		stream_hash: hash.finish(),
	}
}

/// Hands `emit` each [`speed`] row as it finishes, for every one of `sources` in each profile, at two
/// bitrates a live call or stream picks for its size.
fn speeds(sources: &[String], threads: &[NonZeroUsize], mut emit: impl FnMut(SpeedRow)) {
	for name in sources {
		let source = Source::open(name).unwrap_or_else(|err| panic!("reading {name}: {err}"));
		let bitrates = if source.frames[0].height > 720 {
			[3_000_000, 6_000_000]
		} else {
			[1_500_000, 3_000_000]
		};
		for bitrate in bitrates {
			for profile in PROFILES {
				for &threads in threads {
					emit(speed(&source, profile, bitrate, threads));
				}
			}
		}
	}
}

fn main() {
	let mut output = Output::Default;
	let mut positional = Vec::new();
	for arg in std::env::args().skip(1) {
		match arg.as_str() {
			"--json" => {
				assert!(
					matches!(output, Output::Default),
					"--json and --markdown are mutually exclusive"
				);
				output = Output::Json;
			}
			"--markdown" => {
				assert!(
					matches!(output, Output::Default),
					"--json and --markdown are mutually exclusive"
				);
				output = Output::Markdown;
			}
			_ => positional.push(arg),
		}
	}
	let mut args = positional.into_iter();
	let (only_mode, only_source, threads) = (args.next(), args.next(), args.next());
	let timing = only_mode.as_deref() == Some("speed");
	assert!(
		args.next().is_none() && (timing || threads.is_none()),
		"usage: compression [--json|--markdown] [mode] [source], or compression [--json|--markdown] speed [source] [threads]"
	);
	let sources: Vec<_> = source::sources()
		.into_iter()
		.filter(|name| only_source.as_ref().is_none_or(|only| name.starts_with(only.as_str())))
		.collect();
	assert!(!sources.is_empty(), "no sources match {only_source:?}");
	if timing {
		let threads: Vec<_> = threads
			.as_deref()
			.unwrap_or("1")
			.split(',')
			.map(|count| count.parse().expect("a number of threads"))
			.collect();
		if matches!(output, Output::Default) {
			print_speed_header();
			speeds(&sources, &threads, |row| print_speed_row(&row));
			println!();
			return;
		}
		let mut rows = Vec::new();
		speeds(&sources, &threads, |row| rows.push(row));
		match output {
			Output::Default => unreachable!("printed above"),
			Output::Markdown => print_speed_markdown(&rows),
			Output::Json => print_speed_json(&rows),
		}
		return;
	}
	let modes: Vec<_> = [Mode::Live, Mode::LiveQp, Mode::Intra]
		.into_iter()
		.filter(|mode| only_mode.as_ref().is_none_or(|only| *only == mode.to_string()))
		.collect();
	assert!(!modes.is_empty(), "no mode matches {only_mode:?}");
	let mut rows = Vec::new();
	for mode in modes {
		if matches!(output, Output::Default) {
			print_rate_header(mode);
		}
		for name in &sources {
			let source = Source::open(name).unwrap_or_else(|err| panic!("reading {name}: {err}"));
			let anchor = curve(ANCHOR, mode, &source, Threads::One);
			for (codec, threads) in mode.codecs() {
				let measured;
				let test = if codec == ANCHOR && threads == Threads::One {
					&anchor
				} else {
					measured = curve(codec, mode, &source, threads);
					&measured
				};
				let rate = |anchor: &[Point], test: &[Point]| metrics::bd_rate(anchor, test).map(|rate| 100.0 * rate);
				let row = RateRow {
					mode: mode.to_string(),
					source: name.clone(),
					codec: codec.to_string(),
					threads: threads.to_string(),
					psnr_percent: rate(&anchor.psnr, &test.psnr),
					ssim_percent: rate(&anchor.ssim, &test.ssim),
					vmaf_percent: rate(&anchor.vmaf, &test.vmaf),
					stream_hash: test.stream_hash,
				};
				if matches!(output, Output::Default) {
					print_rate_row(&row);
				} else {
					rows.push(row);
				}
			}
		}
		if matches!(output, Output::Default) {
			println!();
		}
	}
	match output {
		Output::Default => {}
		Output::Markdown => print_rates_markdown(&rows),
		Output::Json => print_rates_json(&rows),
	}
}

#[derive(Clone, Copy)]
enum Output {
	Default,
	Json,
	Markdown,
}

fn print_rate_header(mode: Mode) {
	println!("{mode}: BD-rate against {ANCHOR} on one thread; negative spends fewer bits for the same quality\n");
	println!(
		"{:<40} {:>8} {:>8} {:>8}",
		"encoder/source/threads", "PSNR", "SSIM", "VMAF"
	);
}

fn print_rate_row(row: &RateRow) {
	println!("{}", format_rate_row(row));
}

fn format_rate_row(row: &RateRow) -> String {
	let label = format!("{}/{}/{}", row.codec, row.source, row.threads);
	format!(
		"{label:<40} {:>8} {:>8} {:>8}",
		format_rate(row.psnr_percent),
		format_rate(row.ssim_percent),
		format_rate(row.vmaf_percent)
	)
}

fn format_rate(rate: Option<f64>) -> String {
	rate.map_or_else(|| "n/a".to_owned(), |rate| format!("{rate:+.1}%"))
}

fn print_speed_header() {
	println!("speed: kodecs-h264's ms a picture at a variable bitrate, each picture's fastest of {PASSES} passes\n");
	println!(
		"{:<40} {:>7} {:>7} {:>7} {:>7} {:>7} {:>8} {:>8}   stream",
		"encoder/source/bitrate", "threads", "P mean", "P mid", "P max", "IDR", "kbit/s", "PSNR"
	);
}

fn print_speed_row(row: &SpeedRow) {
	println!(
		"{:<40} {:>7} {:>7.1} {:>7.1} {:>7.1} {:>7.1} {:>8.0} {:>8.2}   {:016x}",
		format!("{}/{}", row.codec, row.source),
		row.threads,
		row.mean_ms,
		row.median_ms,
		row.max_ms,
		row.idr_ms,
		row.bitrate_kbit,
		row.psnr,
		row.stream_hash
	);
}

fn print_rates_markdown(rows: &[RateRow]) {
	println!(
		"## H.264 compression\n\nBD-rate against x264 `medium`. Stream hashes cover every encoded rung.\n\n| mode | encoder | source | threads | PSNR | SSIM | VMAF | stream |\n|---|---|---|---:|---:|---:|---:|---|"
	);
	for row in rows {
		println!("{}", format_rate_markdown_row(row));
	}
}

fn format_rate_markdown_row(row: &RateRow) -> String {
	format!(
		"| {} | {} | {} | {} | {} | {} | {} | {:016x} |",
		row.mode,
		row.codec,
		row.source,
		row.threads,
		format_rate(row.psnr_percent),
		format_rate(row.ssim_percent),
		format_rate(row.vmaf_percent),
		row.stream_hash
	)
}

fn print_speed_markdown(rows: &[SpeedRow]) {
	println!(
		"## H.264 speed\n\n| encoder | source/bitrate | threads | P mean ms | P mid ms | P max ms | IDR ms | kbit/s | PSNR | stream |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---|"
	);
	for row in rows {
		println!(
			"| {} | {} | {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.0} | {:.2} | {:016x} |",
			row.codec,
			row.source,
			row.threads,
			row.mean_ms,
			row.median_ms,
			row.max_ms,
			row.idr_ms,
			row.bitrate_kbit,
			row.psnr,
			row.stream_hash
		);
	}
}

fn print_rates_json(rows: &[RateRow]) {
	print!("{{\"schema_version\":1,\"anchor\":\"x264-medium\",\"rows\":[");
	for (i, row) in rows.iter().enumerate() {
		if i > 0 {
			print!(",");
		}
		print!("{}", format_rate_json_row(row));
	}
	println!("]}}");
}

fn format_rate_json_row(row: &RateRow) -> String {
	let json_rate = |rate: Option<f64>| rate.map_or_else(|| "null".to_owned(), |rate| format!("{rate:.6}"));
	format!(
		"{{\"mode\":\"{}\",\"source\":\"{}\",\"codec\":\"{}\",\"threads\":\"{}\",\"psnr_percent\":{},\"ssim_percent\":{},\"vmaf_percent\":{},\"stream_hash\":\"{:016x}\"}}",
		row.mode,
		row.source,
		row.codec,
		row.threads,
		json_rate(row.psnr_percent),
		json_rate(row.ssim_percent),
		json_rate(row.vmaf_percent),
		row.stream_hash
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn row(psnr_percent: Option<f64>, ssim_percent: Option<f64>, vmaf_percent: Option<f64>) -> RateRow {
		RateRow {
			mode: "live".into(),
			source: "test".into(),
			codec: "codec".into(),
			threads: "all".into(),
			psnr_percent,
			ssim_percent,
			vmaf_percent,
			stream_hash: 0,
		}
	}

	#[test]
	fn rate_formatting_handles_missing_values() {
		let row = row(None, Some(-1.25), Some(2.5));
		assert!(format_rate_row(&row).contains("n/a"));
		assert!(format_rate_row(&row).contains("-1.2%"));
		assert!(format_rate_row(&row).contains("+2.5%"));
		assert!(format_rate_markdown_row(&row).contains("| n/a | -1.2% | +2.5% |"));
	}

	#[test]
	fn rate_json_uses_null_for_missing_values() {
		let json = format_rate_json_row(&row(None, Some(-1.25), None));
		assert!(json.contains("\"psnr_percent\":null"));
		assert!(json.contains("\"ssim_percent\":-1.250000"));
		assert!(json.contains("\"vmaf_percent\":null"));
	}
}

fn print_speed_json(rows: &[SpeedRow]) {
	print!("{{\"schema_version\":1,\"rows\":[");
	for (i, row) in rows.iter().enumerate() {
		if i > 0 {
			print!(",");
		}
		print!(
			"{{\"codec\":\"{}\",\"source\":\"{}\",\"threads\":{},\"mean_ms\":{:.6},\"median_ms\":{:.6},\"max_ms\":{:.6},\"idr_ms\":{:.6},\"bitrate_kbit\":{:.6},\"psnr\":{:.6},\"stream_hash\":\"{:016x}\"}}",
			row.codec,
			row.source,
			row.threads,
			row.mean_ms,
			row.median_ms,
			row.max_ms,
			row.idr_ms,
			row.bitrate_kbit,
			row.psnr,
			row.stream_hash
		);
	}
	println!("]}}");
}
