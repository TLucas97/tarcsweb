export {};

type PeakRequest = { channels: Float32Array[]; bars: number };

self.onmessage = ({ data: { channels, bars } }: MessageEvent<PeakRequest>) => {
  const peaks = new Float32Array(bars);
  for (const samples of channels) {
    for (let bar = 0; bar < bars; bar++) {
      const first = Math.floor(bar * samples.length / bars);
      const last = Math.floor((bar + 1) * samples.length / bars);
      let peak = peaks[bar];
      for (let i = first; i < last; i++) peak = Math.max(peak, Math.abs(samples[i]));
      peaks[bar] = peak;
    }
  }
  self.postMessage(peaks, { transfer: [peaks.buffer] });
};
