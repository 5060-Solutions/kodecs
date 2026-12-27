// All video metrics are over the cropped, tightly packed Y, Cb and Cr samples.
export function difference(a, b) {
  if (!a.length || a.length !== b.length) throw Error("Different I420 lengths");
  let delta = 0, squared = 0;
  for (let i = 0; i < a.length; i++) {
    const d = a[i] - b[i];
    delta = Math.max(delta, Math.abs(d));
    squared += d * d;
  }
  return {delta, psnr: 10 * Math.log10(255 ** 2 * a.length / squared)};
}

export function frameData(frame) {
  const {width, height, tag} = frame;
  return {width, height, tag, pixels: frame.i420()};
}

// Limited-range BT.709 bars with a moving luma sweep and a bouncing disc.
export function pattern(w, h, tick) {
  const image = new Uint8Array(w*h*1.5);
  const cx = w * (.5 + .36 * Math.sin(tick / 17));
  const cy = h * (.52 + .29 * Math.cos(tick / 11));
  const bars = [[198,128,128],[177,38,143],[160,162,30],[145,56,44],
                [104,199,208],[81,93,224],[57,212,115],[28,128,128]];
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const radius = Math.hypot(x-cx, y-cy) / h;
      let [luma, u, v] = bars[Math.floor(x*8/w)];
      if (y > h*.76) {
        luma = 16 + (x + tick*2) % w * 219 / w;
        u = v = 128;
      }
      if (radius < .16) {
        luma = radius > .136 ? 235 : 32 + 95 * radius;
        u = 128; v = 128;
      }
      image[y*w+x] = luma;
      if ((x|y) % 2 === 0) {
        const i = w*h + y*w/4 + x/2;
        image[i] = u;
        image[i + w*h/4] = v;
      }
    }
  }
  return image;
}
