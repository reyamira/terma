// Original Terma film score. Run: bun site/film/score.ts
// 120 BPM, D major; felt keys, rounded bass, brushed pulse, and authored UI foley.
// No samples, packages, network access, or external synthesis tools.
import { mkdir } from "node:fs/promises";

const rate = 48_000;
const seconds = 54;
const frames = rate * seconds;
const left = new Float32Array(frames);
const right = new Float32Array(frames);
const tau = Math.PI * 2;
let seed = 0x7465726d;
function noise() {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return (seed >>> 0) / 0x80000000 - 1;
}
const hz = (midi: number) => 440 * 2 ** ((midi - 69) / 12);

function voice(start: number, duration: number, gain: number, pan: number, sample: (time: number) => number) {
  const from = Math.round(start * rate);
  const count = Math.min(Math.ceil(duration * rate), frames - from);
  const l = gain * Math.cos((pan + 1) * Math.PI / 4);
  const r = gain * Math.sin((pan + 1) * Math.PI / 4);
  for (let i = 0; i < count; i++) {
    const value = sample(i / rate);
    left[from + i] += value * l;
    right[from + i] += value * r;
  }
}

function key(start: number, midi: number, gain = 0.09, pan = 0, length = 2.6) {
  const frequency = hz(midi);
  const phase = noise() * 0.12;
  voice(start, length, gain, pan, (t) => {
    const attack = 1 - Math.exp(-t / 0.004);
    const release = Math.min(1, (length - t) / 0.12);
    const fundamental = Math.sin(tau * frequency * t + phase) * Math.exp(-t / 0.79);
    const felt = 0.24 * Math.sin(tau * frequency * 2.001 * t) * Math.exp(-t / 0.31)
      + 0.065 * Math.sin(tau * frequency * 3.997 * t) * Math.exp(-t / 0.12);
    return attack * release * (fundamental + felt);
  });
}

function bass(start: number, midi: number, gain = 0.11, length = 0.7) {
  const frequency = hz(midi);
  voice(start, length, gain, -0.03, (t) => {
    const envelope = (1 - Math.exp(-t / 0.016)) * Math.exp(-t / 0.27) * Math.min(1, (length - t) / 0.1);
    return envelope * (Math.sin(tau * frequency * t) + 0.15 * Math.sin(tau * frequency * 2 * t));
  });
}

function tick(start: number, strength = 1, kind: "key" | "click" | "return" | "brush" = "key") {
  const length = kind === "return" ? 0.15 : kind === "brush" ? 0.12 : 0.075;
  const frequency = kind === "return" ? 172 : kind === "click" ? 470 : 820 + noise() * 90;
  const gain = (kind === "brush" ? 0.018 : kind === "key" ? 0.045 : 0.07) * strength;
  let filtered = 0;
  voice(start, length, gain, noise() * 0.18, (t) => {
    filtered += 0.22 * (noise() - filtered);
    const envelope = (1 - Math.exp(-t / 0.0008)) * Math.exp(-t / (kind === "brush" ? 0.024 : 0.012));
    const wood = Math.sin(tau * frequency * t) * Math.exp(-t / 0.016);
    return envelope * (filtered * 0.7 + wood * 0.45);
  });
  if (kind === "return") tick(start + 0.035, 0.35 * strength, "click");
}

function typing(start: number, end: number) {
  let time = start;
  let index = 0;
  while (time < end) {
    tick(time, 0.65 + (noise() + 1) * 0.17);
    time += 0.062 + (noise() + 1) * 0.025 + (index++ % 9 === 7 ? 0.13 : 0);
  }
}

function transition(start: number, gain = 0.027) {
  let filtered = 0;
  voice(start, 0.7, gain, 0.1, (t) => {
    filtered += 0.035 * (noise() - filtered);
    return filtered * Math.sin(Math.PI * t / 0.7) ** 2;
  });
}

// Twenty-seven two-second bars. Leave room around the fault and the final answer.
const harmony = [
  { root: 38, chord: [62, 66, 69, 73, 76] }, // Dmaj9
  { root: 35, chord: [59, 62, 66, 69, 73] }, // Bm9
  { root: 31, chord: [59, 62, 66, 69, 74] }, // Gmaj9
  { root: 33, chord: [61, 64, 69, 71, 76] }, // Aadd9
];
for (let bar = 0; bar < 25; bar++) {
  const start = bar * 2;
  const bridge = start >= 20 && start < 32;
  const phrase = harmony[Math.floor(bar / 2) % harmony.length];
  const energy = start < 6 ? 0.64 : bridge ? 0.58 : start >= 46 ? 0.55 : 1;
  // Alternating negative space prevents an unbroken arpeggiator texture.
  const notes = bar % 2 === 0 ? [[0, 0], [0.75, 2], [1.5, 4]] : [[0.25, 1], [1.25, 3]];
  for (const [offset, degree] of notes) {
    key(start + offset, phrase.chord[degree], 0.1 * energy, (degree - 2) * 0.16);
  }
  if (bar % 2 === 0) {
    key(start + 0.03, phrase.chord[1] - 12, 0.045 * energy, -0.32, 3.6);
    key(start + 0.065, phrase.chord[3] - 12, 0.036 * energy, 0.3, 3.6);
  }
  if (start >= 6 && start < 46) {
    bass(start, phrase.root, 0.13 * energy);
    if (!bridge && bar % 2 === 1) bass(start + 1.5, phrase.root + 7, 0.055);
    for (const offset of [0.5, 1.5]) tick(start + offset, energy * 0.6, "brush");
  }
}

// Synchronized foley: key travel and return are separate, not tonal notification beeps.
typing(0.3, 3.5);
tick(4, 1, "return");
transition(4.5);
key(4.5, 69, 0.07, -0.22);
key(4.75, 73, 0.055, 0.22);
typing(7.1, 9.3);
tick(9.45, 0.8, "return");
transition(10);
for (const time of [13, 16, 19, 24, 26.5, 34, 35.5, 37, 40, 42, 43, 44]) {
  tick(time, time === 19 ? 1.1 : 0.8, "click");
}
// The same two-note idea falls at the mismatch, then rises at the exact successful Apply.
key(21, 73, 0.15, -0.12, 1.1);
key(21.25, 69, 0.14, 0.12, 1.3);
transition(24, 0.022);
key(26.5, 66, 0.065, 0.1, 1.2);
typing(28.5, 30);
tick(30.05, 0.7, "return");
transition(32);
tick(32, 0.85, "return");
tick(38.5, 1.1, "click");
key(38.5, 69, 0.17, -0.12, 1.5);
key(38.75, 73, 0.17, 0.12, 1.8);
key(39, 78, 0.085, 0.24, 1.7);
transition(40, 0.018);
transition(44, 0.02);
transition(46.5, 0.024);
key(46.5, 69, 0.08, -0.2);
key(46.75, 73, 0.065, 0.2);
// Resolve the original motif on the mark; let the room finish before 54 seconds.
bass(50.5, 38, 0.13, 1.1);
for (const [index, note] of [62, 66, 69, 73, 78].entries()) {
  key(50.5 + index * 0.025, note, index === 4 ? 0.085 : 0.065, (index - 2) * 0.17, 3.3);
}

// Cross-fed, damped early reflections. Feedback makes a small room, not a long wash.
const delayA = Math.round(rate * 0.113);
const delayB = Math.round(rate * 0.173);
let dampL = 0;
let dampR = 0;
for (let i = 0; i < frames; i++) {
  dampL += 0.14 * ((i >= delayA ? right[i - delayA] : 0) - dampL);
  dampR += 0.14 * ((i >= delayB ? left[i - delayB] : 0) - dampR);
  left[i] += dampL * 0.19;
  right[i] += dampR * 0.19;
  const fadeIn = Math.min(1, i / (rate * 0.12));
  const fadeOut = Math.min(1, (frames - 1 - i) / (rate * 0.65));
  left[i] *= fadeIn * fadeOut;
  right[i] *= fadeIn * fadeOut;
}

// ITU-R BS.1770 K weighting, stereo energy, 400 ms blocks / 100 ms steps,
// and the EBU R128 absolute (-70 LUFS) and relative (-10 LU) gates.
function biquad(b: number[], a: number[]) {
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  return (x: number) => {
    const y = b[0] * x + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
    x2 = x1; x1 = x; y2 = y1; y1 = y;
    return y;
  };
}
const filters = [left, right].map(() => [
  biquad([1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, 0.73248077421585]),
  biquad([1, -2, 1], [1, -1.99004745483398, 0.99007225036621]),
]);
const hop = rate / 10;
const energy = new Float64Array(seconds * 10);
let peak = 0;
for (let i = 0; i < frames; i++) {
  for (let channel = 0; channel < 2; channel++) {
    const sample = channel === 0 ? left[i] : right[i];
    peak = Math.max(peak, Math.abs(sample));
    const weighted = filters[channel][1](filters[channel][0](sample));
    energy[Math.floor(i / hop)] += weighted * weighted / (hop * 4);
  }
}
const loudness = (power: number) => -0.691 + 10 * Math.log10(power);
const blocks: number[] = [];
for (let i = 0; i <= energy.length - 4; i++) {
  const power = energy[i] + energy[i + 1] + energy[i + 2] + energy[i + 3];
  if (loudness(power) > -70) blocks.push(power);
}
const preliminaryPower = blocks.reduce((sum, value) => sum + value, 0) / blocks.length;
const relativeGate = loudness(preliminaryPower) - 10;
const gated = blocks.filter((power) => loudness(power) > relativeGate);
const integrated = loudness(gated.reduce((sum, value) => sum + value, 0) / gated.length);
const gain = Math.min(10 ** ((-18 - integrated) / 20), 10 ** (-1.2 / 20) / peak);

// Interleaved, little-endian, 24-bit stereo PCM with deterministic TPDF dither.
const bytes = frames * 6;
const wav = Buffer.alloc(44 + bytes);
wav.write("RIFF", 0); wav.writeUInt32LE(36 + bytes, 4); wav.write("WAVEfmt ", 8);
wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(2, 22);
wav.writeUInt32LE(rate, 24); wav.writeUInt32LE(rate * 6, 28);
wav.writeUInt16LE(6, 32); wav.writeUInt16LE(24, 34);
wav.write("data", 36); wav.writeUInt32LE(bytes, 40);
for (let i = 0; i < frames; i++) {
  for (let channel = 0; channel < 2; channel++) {
    const value = (channel === 0 ? left[i] : right[i]) * gain;
    wav.writeIntLE(Math.round(value * 8_388_607 + (noise() + noise()) * 0.5), 44 + i * 6 + channel * 3, 3);
  }
}
const output = new URL("./assets/score.wav", import.meta.url);
await mkdir(new URL("./assets/", import.meta.url), { recursive: true });
await Bun.write(output, wav);
console.log(`score.wav: ${seconds}s, 120 BPM, 48 kHz stereo / 24-bit PCM`);
console.log(`Integrated ${(integrated + 20 * Math.log10(gain)).toFixed(2)} LUFS; sample peak ${(20 * Math.log10(peak * gain)).toFixed(2)} dBFS`);
