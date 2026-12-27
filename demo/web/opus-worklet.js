// The audio thread only gathers samples and playout buffers. The Worker owns
// the codec and exchanges PCM directly over a MessageChannel.
class Playground extends AudioWorkletProcessor {
  constructor({processorOptions:{settings,mic}}) {
    super();
    this.settings = settings;
    this.mic = mic;
    this.offset = 0;
    this.position = 0;
    this.inFlight = 0;
    this.queue = [];
    this.index = 0;
    this.phase = 0;
    this.nextPlot = 0;
    this.port.onmessage = ({data}) => {
      if (!this.codec) {
        this.codec = data;
        this.codec.onmessage = e => this.queue.push(e.data);
      } else this.settings = data;
    };
  }

  // Voiced pulses with moving formants and a gap long enough to enter DTX.
  voice() {
    const t = this.position++ % (sampleRate * 2) / sampleRate;
    if (t > 1.25) return 0;
    this.phase += 2 * Math.PI * (125 + 16*Math.sin(7*t)) / sampleRate;
    const envelope = Math.sin(4*Math.PI*t)**2;
    return .16 * envelope * (Math.sin(this.phase) + .6*Math.sin(4*this.phase)
      + .3*Math.sin(11*this.phase + 3*Math.cos(8*t)));
  }

  process(inputs,outputs) {
    if (!this.codec) return true;
    const out = outputs[0][0];
    const input = inputs[0][0];
    for (let i=0; i<out.length; i++) {
      if (!this.offset) this.raw = new Float32Array(this.settings.samples);
      this.raw[this.offset++] = this.mic ? (input?.[i] ?? 0) : this.voice();
      if (this.offset === this.raw.length) {
        // Cap the playout backlog at one packet plus the longest allowed
        // frame of scheduling slack. Report overload instead of building delay.
        if (this.inFlight > sampleRate * .06) {
          this.offset = 0;
          this.port.postMessage({overload:true});
          return false;
        }
        this.inFlight += this.raw.length;
        this.codec.postMessage({...this.settings,raw:this.raw},[this.raw.buffer]);
        this.offset = 0;
      }
      const packet = this.queue[0];
      if (!packet) continue;
      const samples = packet[this.settings.audio];
      out[i] = samples[this.index++];
      this.inFlight--;
      if (this.index === samples.length) {
        this.index = 0;
        this.queue.shift();
        const {stats} = packet;
        if (currentFrame >= this.nextPlot || stats.lost || stats.sent !== stats.received) {
          this.port.postMessage({...stats, samples, audio:this.settings.audio},[samples.buffer]);
          this.nextPlot = currentFrame + sampleRate/30;
        }
      }
    }
    return true;
  }
}
registerProcessor("playground",Playground);
