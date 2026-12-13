import type { Replay } from "./format";

export interface PlaybackState {
  readonly positionMs: number;
  readonly playing: boolean;
  readonly speed: number;
  readonly frameIndex: number;
  readonly stepIndex: number;
}

/** Supply a clock to use the engine outside a browser or with a controlled timeline. */
export interface PlaybackClock {
  now(): number;
  request(callback: (time: number) => void): number;
  cancel(handle: number): void;
}

const browserClock: PlaybackClock = {
  now: () => performance.now(),
  request: callback => requestAnimationFrame(callback),
  cancel: handle => cancelAnimationFrame(handle),
};

export const INITIAL_PLAYBACK_STATE: PlaybackState = {
  positionMs: 0,
  playing: false,
  speed: 1,
  frameIndex: 0,
  stepIndex: 0,
};

const COLOR_KEYS = ["fg", "bg"] as const;
const FLAG_KEYS = ["bold", "italic", "underline"] as const;
const NON_TERMINAL_TEXT = /[\r\n\u001b]/;
const HEX_COLOR = /^#[\da-f]{6}$/i;

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function nonnegative(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

function invalid(): never {
  throw new Error("This file is not a valid Terma replay.");
}

function validControl(value: unknown): boolean {
  return record(value) && typeof value.id === "string" && typeof value.role === "string" &&
    typeof value.label === "string" && typeof value.focused === "boolean" &&
    typeof value.disabled === "boolean" && Array.isArray(value.actions) &&
    value.actions.every(action => typeof action === "string");
}

function validToolCall(value: unknown): boolean {
  return record(value) && typeof value.name === "string" && record(value.arguments);
}

/** Validate the versioned wire format without copying terminal snapshots. */
export function parseReplay(value: unknown): Replay {
  if (!record(value) || value.version !== 2 ||
      !Number.isSafeInteger(value.cols) || (value.cols as number) <= 0 ||
      !Number.isSafeInteger(value.rows) || (value.rows as number) <= 0 ||
      !nonnegative(value.durationMs) || value.durationMs <= 0 ||
      !Array.isArray(value.frames) || value.frames.length === 0 ||
      !Array.isArray(value.steps) || value.steps.length === 0) invalid();

  let previous = 0;
  for (let index = 0; index < value.frames.length; index++) {
    const frame: unknown = value.frames[index];
    if (!record(frame) || !nonnegative(frame.atMs) || frame.atMs < previous ||
        frame.atMs > value.durationMs || (index === 0 && frame.atMs !== 0) ||
        !Array.isArray(frame.lines) || frame.lines.length > (value.rows as number)) invalid();
    previous = frame.atMs;
    for (const line of frame.lines) {
      if (!Array.isArray(line)) invalid();
      for (const run of line) {
        if (!record(run) || typeof run.text !== "string" || NON_TERMINAL_TEXT.test(run.text)) invalid();
        for (const key of COLOR_KEYS) {
          if (run[key] !== undefined && (typeof run[key] !== "string" || !HEX_COLOR.test(run[key]))) invalid();
        }
        for (const key of FLAG_KEYS) {
          if (run[key] !== undefined && typeof run[key] !== "boolean") invalid();
        }
      }
    }
  }

  previous = 0;
  for (let index = 0; index < value.steps.length; index++) {
    const step: unknown = value.steps[index];
    if (!record(step) || !nonnegative(step.atMs) || step.atMs < previous ||
        step.atMs > value.durationMs || (index === 0 && step.atMs !== 0) ||
        typeof step.title !== "string" || typeof step.detail !== "string" ||
        typeof step.command !== "string" || !nonnegative(step.pane) || !Number.isSafeInteger(step.pane) ||
        !Array.isArray(step.controls) || !step.controls.every(validControl) ||
        !Array.isArray(step.mcp) || !step.mcp.length || !step.mcp.every(validToolCall)) invalid();
    previous = step.atMs;
  }
  return value as unknown as Replay;
}

function indexAt(items: readonly { atMs: number }[], positionMs: number): number {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if (items[middle]!.atMs <= positionMs) low = middle + 1;
    else high = middle;
  }
  return Math.max(0, low - 1);
}

/** A framework-independent, full-snapshot timeline. The caller owns visibility policy. */
export class PlaybackEngine {
  private snapshot: PlaybackState = INITIAL_PLAYBACK_STATE;
  private listeners = new Set<(state: PlaybackState) => void>();
  private handle: number | null = null;
  private anchorTime = 0;
  private anchorPosition = 0;
  private disposed = false;

  constructor(readonly replay: Replay, private readonly clock: PlaybackClock = browserClock) {
    this.snapshot = {
      ...INITIAL_PLAYBACK_STATE,
      frameIndex: indexAt(replay.frames, 0),
      stepIndex: indexAt(replay.steps, 0),
    };
  }

  get state(): PlaybackState {
    return this.snapshot;
  }

  subscribe(listener: (state: PlaybackState) => void): () => void {
    if (this.disposed) return () => {};
    this.listeners.add(listener);
    listener(this.snapshot);
    return () => { this.listeners.delete(listener); };
  }

  play(): void {
    if (this.disposed || this.snapshot.playing) return;
    const position = this.snapshot.positionMs >= this.replay.durationMs ? 0 : this.snapshot.positionMs;
    this.anchorPosition = position;
    this.anchorTime = this.clock.now();
    this.publish(position, true);
    this.schedule();
  }

  pause(): void {
    if (this.disposed || !this.snapshot.playing) return;
    const position = this.positionAt(this.clock.now());
    this.cancel();
    this.publish(position, false);
  }

  toggle(): void {
    if (this.snapshot.playing) this.pause();
    else this.play();
  }

  seek(positionMs: number): void {
    if (this.disposed) return;
    if (!Number.isFinite(positionMs)) throw new RangeError("Replay time must be finite.");
    const position = Math.max(0, Math.min(this.replay.durationMs, positionMs));
    this.anchorPosition = position;
    this.anchorTime = this.clock.now();
    const playing = this.snapshot.playing && position < this.replay.durationMs;
    if (!playing) this.cancel();
    this.publish(position, playing);
  }

  selectStep(index: number): void {
    const step = this.replay.steps[index];
    if (!step) throw new RangeError("Replay step does not exist.");
    this.seek(step.atMs);
  }

  setSpeed(speed: number): void {
    if (this.disposed) return;
    if (!Number.isFinite(speed) || speed <= 0) throw new RangeError("Replay speed must be positive and finite.");
    const now = this.clock.now();
    const position = this.snapshot.playing ? this.positionAt(now) : this.snapshot.positionMs;
    this.anchorPosition = position;
    this.anchorTime = now;
    const playing = this.snapshot.playing && position < this.replay.durationMs;
    if (!playing) this.cancel();
    this.publish(position, playing, speed);
  }

  dispose(): void {
    this.cancel();
    this.disposed = true;
    this.listeners.clear();
  }

  private positionAt(time: number): number {
    return Math.min(this.replay.durationMs,
      this.anchorPosition + Math.max(0, time - this.anchorTime) * this.snapshot.speed);
  }

  private schedule(): void {
    if (this.disposed || !this.snapshot.playing || this.handle !== null) return;
    this.handle = this.clock.request(time => {
      this.handle = null;
      const position = this.positionAt(time);
      this.publish(position, position < this.replay.durationMs);
      this.schedule();
    });
  }

  private cancel(): void {
    if (this.handle !== null) this.clock.cancel(this.handle);
    this.handle = null;
  }

  private publish(positionMs: number, playing: boolean, speed = this.snapshot.speed): void {
    this.snapshot = {
      positionMs,
      playing,
      speed,
      frameIndex: indexAt(this.replay.frames, positionMs),
      stepIndex: indexAt(this.replay.steps, positionMs),
    };
    for (const listener of this.listeners) listener(this.snapshot);
  }
}
