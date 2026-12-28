use super::*;
use crate::fixture::warnings;

#[test]
fn a_quiet_pid_starts_a_new_burst_between_summary_ticks() {
	let lines = warnings(|| {
		let mut now = Instant::now();
		let mut log = Log::default();
		let error = super::super::Error::Malformed("broken PES".into());
		log.record(Pid(97), &error, now);
		now += INTERVAL / 2;
		log.record(Pid(97), &error, now);
		now += INTERVAL / 2;
		log.flush(now);
		// This PID is quiet for a full interval before the next global summary tick.
		now += INTERVAL / 2;
		log.record(Pid(97), &error, now);
	});
	assert_eq!(
		lines,
		[
			"dropped a damaged TS unit count=1",
			"TS damaged-unit summary count=1",
			"dropped a damaged TS unit count=1",
		]
	);
}

#[test]
fn a_continuous_burst_logs_one_summary_per_interval() {
	let lines = warnings(|| {
		let mut now = Instant::now();
		let mut log = Log::default();
		let error = super::super::Error::Malformed("broken PES".into());
		log.record(Pid(97), &error, now);
		for _ in 0..4 {
			now += INTERVAL / 2;
			log.record(Pid(97), &error, now);
		}
	});
	assert_eq!(
		lines,
		[
			"dropped a damaged TS unit count=1",
			"TS damaged-unit summary count=1",
			"TS damaged-unit summary count=2",
			"TS damaged-unit summary count=1",
		]
	);
}
