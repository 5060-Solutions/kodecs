//! Check allocation counts with swole bench --out metrics.json -- -p kodecs-aec-harness --bench aec.
//! Every case keeps its filter state across calls, as a stream does.
#![forbid(unsafe_code)]
use kodecs_aec::{AudioProcessor, FrameRate, Resampler, Stream};
use swole::bench;

struct Duplex {
	dsp: AudioProcessor,
	planes: [[f32; 480]; 2],
	bands: [[f32; 480]; 2],
}

impl Duplex {
	fn run(&mut self) -> bool {
		let [l, r] = &mut self.planes;
		let [a, b] = &mut self.bands;
		self.dsp.process_render(&[l, r], &mut [a, b]).unwrap();
		self.dsp.process_capture(&mut [l, r]).unwrap().saturated
	}
}

/// A stereo 48 kHz duplex, ten frames into a loud signal.
fn loud() -> Duplex {
	let stream = Stream::new(FrameRate::Khz48, 2);
	let mut duplex = Duplex {
		dsp: AudioProcessor::new(stream, stream).unwrap(),
		planes: [[0.0; 480]; 2],
		bands: [[0.0; 480]; 2],
	};
	for _ in 0..10 {
		refill(&mut duplex);
		duplex.run();
	}
	duplex
}

/// The same stream after a second of digital silence, where a decaying pole would
/// sit at a subnormal if nothing flushed it.
fn silent() -> Duplex {
	let mut duplex = loud();
	for _ in 0..100 {
		mute(&mut duplex);
		duplex.run();
	}
	duplex
}

fn refill(duplex: &mut Duplex) {
	for (i, x) in duplex.planes.as_flattened_mut().iter_mut().enumerate() {
		*x = if i % 48 < 24 { 0.5 } else { -2.0 };
	}
}

fn mute(duplex: &mut Duplex) {
	duplex.planes = [[0.0; 480]; 2];
}

#[bench(setup = loud, before = refill)]
fn stereo_quantum(duplex: &mut Duplex) -> bool {
	duplex.run()
}

#[bench(setup = silent, before = mute)]
fn silence_after_signal(duplex: &mut Duplex) -> bool {
	duplex.run()
}

fn resamplers() -> (Resampler, Resampler, [f32; 480]) {
	(
		Resampler::downsample(FrameRate::Khz48),
		Resampler::upsample(FrameRate::Khz48),
		[0.5; 480],
	)
}

#[bench(setup = resamplers)]
fn resample_quantum((down, up, full): &mut (Resampler, Resampler, [f32; 480])) -> f32 {
	let mut low = [0.0; 160];
	down.process(full, &mut low).unwrap();
	up.process(&low, full).unwrap();
	full[0]
}

fn main() {
	swole::main();
}
