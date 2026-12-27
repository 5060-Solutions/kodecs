import init, { Decoder, Encoder, nal_ranges } from "./pkg/kodecs_demo_wasm.js";
import { difference, frameData, pattern } from "./media.js";

const width = 256, height = 144, fps = 30;
let decoder, encoder;
let tick = 0;
const sizes = [];

const ready = init().then(() => {
  decoder = new Decoder();
  encoder = new Encoder(width, height, fps, 4000000);
});

self.onmessage = async ({data: {mode, value, key}}) => {
  try {
    await ready;
    encoder.set_rate(mode, value);
    const source = pattern(width, height, tick);
    const au = encoder.encode(source, key);
    decoder.decode(au, tick++, 0);
    const frame = frameData(decoder.next());
    const {psnr} = difference(source, frame.pixels);
    sizes.push(au.length);
    if (sizes.length > fps) sizes.shift();
    const kbps = sizes.reduce((a,b) => a+b) * 8 * fps / sizes.length / 1000;
    const ranges = nal_ranges(au), units = [];
    for (let i=0; i<ranges.length; i+=2) {
      const type = au[ranges[i]] & 31;
      const label = ({1:"P",5:"IDR",7:"SPS",8:"PPS",12:"Filler"})[type] ?? "NAL " + type;
      units.push(label + " · " + ranges[i+1] + " B");
    }
    self.postMessage({frame, psnr, kbps, mode, value, units, bytes: au.length}, [frame.pixels.buffer]);
  } catch (error) {
    self.postMessage({error: error.message});
  }
};
