import init, { Opus } from "./pkg/kodecs_demo_wasm.js";


let credit = 0, remaining = 0, previous = "", lostFrames = 0, plc = 0;
let packets = 0, longest = 0, streak = 0;
self.onmessage = async ({data:port}) => {
  await init();
  const opus = new Opus();
  port.onmessage = ({data:{raw,bitrate,dtx,loss,burst}}) => {
    const settings = [loss,burst,raw.length].join("/");
    if (settings !== previous) {
      previous = settings;
      remaining = credit = lostFrames = plc = packets = longest = streak = 0;
    }
    // Accumulate fractional losses, then spend exactly one burst. Over a long
    // stream the percentage stays constant as the cluster size changes.
    credit += loss;
    if (credit >= 100*burst) {
      remaining = burst;
      credit -= 100*burst;
    }
    const lost = remaining > 0;
    if (lost) remaining--;
    const decoded = opus.process(raw, bitrate, dtx, lost, loss);
    if (lost) {
      lostFrames++;
      plc += decoded.length;
      longest = Math.max(longest,++streak);
    } else streak = 0;
    const config = opus.toc >> 3;
    const mode = config < 12 ? "SILK" : config < 16 ? "Hybrid" : "CELT";
    const bandwidth = config < 12 ? ["NB","MB","WB"][config >> 2]
      : config < 16 ? ["SWB","FB"][(config-12) >> 1]
      : ["NB","WB","SWB","FB"][(config-16) >> 2];
    const {bytes,in_dtx,sent,received} = opus;
    port.postMessage({raw,decoded,stats:{packets:++packets,mode,bandwidth,bytes,in_dtx,
      sent,received,lost,lostFrames,plc,longest,bitrate,loss,burst,dtx}},[raw.buffer,decoded.buffer]);
  };
  self.postMessage("ready");
};
