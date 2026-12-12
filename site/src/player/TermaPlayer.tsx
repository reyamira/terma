import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Replay, Run } from "./format";
import { INITIAL_PLAYBACK_STATE, PlaybackEngine, parseReplay } from "./engine";
import "./player.css";

const icons = {
  play: "m9 5 11 7-11 7Z",
  pause: "M8 5v14M16 5v14",
  previous: "M6 5v14m13-14L8 12l11 7Z",
  next: "M18 5v14M5 5l11 7-11 7Z",
  copy: "M9 8h11v13H9ZM15 8V3H4v13h5",
  fullscreen: "M9 3H3v6m12-6h6v6M3 15v6h6m12-6v6h-6",
  exit: "M3 9h6V3m6 0v6h6M9 21v-6H3m12 6v-6h6",
  retry: "M20 11a8 8 0 1 0-2 6M20 4v7h-7",
} as const;

function Icon(props: { name: keyof typeof icons }) {
  return <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="square" stroke-linejoin="miter" aria-hidden="true"><path d={icons[props.name]} /></svg>;
}

function clockLabel(milliseconds: number): string {
  const seconds = Math.floor(milliseconds / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

function runStyle(run: Run): JSX.CSSProperties {
  return {
    color: run.fg,
    "background-color": run.bg,
    "font-weight": run.bold ? "700" : undefined,
    "font-style": run.italic ? "italic" : undefined,
    "text-decoration": run.underline ? "underline" : undefined,
  };
}

export default function TermaPlayer(props: { src: string }) {
  let root!: HTMLDivElement;
  let viewport!: HTMLDivElement;
  let engine: PlaybackEngine | null = null;
  let requestedPlay = false;
  let messageTimer: number | undefined;
  const [replay, setReplay] = createSignal<Replay | null>(null);
  const [state, setState] = createSignal(INITIAL_PLAYBACK_STATE);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal("");
  const [reload, setReload] = createSignal(0);
  const [notice, setNotice] = createSignal("");
  const [width, setWidth] = createSignal(0);
  const [zoomed, setZoomed] = createSignal(false);
  const [fullscreen, setFullscreen] = createSignal(false);
  const [canFullscreen, setCanFullscreen] = createSignal(false);
  const frame = createMemo(() => replay()?.frames[state().frameIndex]);
  const step = createMemo(() => replay()?.steps[state().stepIndex]);
  const progress = createMemo(() => replay() ? state().positionMs / replay()!.durationMs * 100 : 0);
  const fitSize = createMemo(() => width() && replay()
    ? Math.min(fullscreen() ? 20 : 16, (width() - 32) / (replay()!.cols * 0.61))
    : 12);
  const fontSize = () => zoomed() ? Math.max(14, fitSize()) : fitSize();

  createEffect(() => step(), () => {
    const list = root.querySelector<HTMLElement>(".tp-step-list");
    const current = list?.querySelector<HTMLElement>('[aria-current="step"]');
    if (list && current && list.scrollWidth > list.clientWidth) {
      list.scrollLeft = current.offsetLeft - (list.clientWidth - current.offsetWidth) / 2;
    }
  });

  function announce(message: string) {
    clearTimeout(messageTimer);
    setNotice(message);
    messageTimer = window.setTimeout(() => setNotice(""), 5000);
  }

  function playRequested() {
    if (document.hidden) return;
    if (engine) engine.play();
    else if (loading()) requestedPlay = true;
  }

  function togglePlayback() {
    if (!engine) return;
    engine.toggle();
  }

  function selectStep(index: number) {
    if (!engine) return;
    engine.pause();
    engine.selectStep(index);
  }

  function moveStep(offset: number) {
    if (!engine) return;
    const index = Math.max(0, Math.min(engine.replay.steps.length - 1, engine.state.stepIndex + offset));
    selectStep(index);
  }

  async function copyCommand() {
    const command = step()?.command;
    if (!command) return;
    try {
      await navigator.clipboard.writeText(command);
      announce("Command copied.");
    } catch {
      announce("Copy unavailable. Select the command.");
    }
  }

  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement === root) await document.exitFullscreen();
      else await root.requestFullscreen();
    } catch {
      announce("Fullscreen is unavailable in this browser.");
    }
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.defaultPrevented ||
        (event.target instanceof Element && event.target.closest("button, input, select, textarea, a, [contenteditable]"))) return;
    if (!engine) return;
    switch (event.key.toLowerCase()) {
      case " ": case "k": togglePlayback(); break;
      case "arrowleft": case "j": engine.seek(engine.state.positionMs - 5000); break;
      case "arrowright": case "l": engine.seek(engine.state.positionMs + 5000); break;
      case "home": engine.seek(0); break;
      case "end": engine.seek(engine.replay.durationMs); break;
      case "f": if (canFullscreen()) void toggleFullscreen(); break;
      default: return;
    }
    event.preventDefault();
  }

  createEffect(
    () => [props.src, reload()] as const,
    ([src]) => {
      const abort = new AbortController();
      let cancelled = false;
      let localEngine: PlaybackEngine | null = null;
      let unsubscribe: (() => void) | undefined;
      setLoading(true);
      setError("");
      setReplay(null);
      setState(INITIAL_PLAYBACK_STATE);
      setNotice("");
      void (async () => {
        try {
          const response = await fetch(src, { signal: abort.signal });
          if (!response.ok) throw new Error(`Replay request failed (${response.status}).`);
          const artifact = parseReplay(await response.json());
          if (cancelled) return;
          localEngine = new PlaybackEngine(artifact);
          engine = localEngine;
          unsubscribe = localEngine.subscribe(setState);
          setReplay(artifact);
          setLoading(false);
          if (requestedPlay && !document.hidden) localEngine.play();
          requestedPlay = false;
        } catch (failure) {
          if (cancelled) return;
          setLoading(false);
          requestedPlay = false;
          setError(failure instanceof SyntaxError || (failure instanceof Error && failure.message === "This file is not a valid Terma replay.")
            ? "This file is not a valid Terma replay." : "The replay could not load. Check your connection and try again.");
        }
      })();
      return () => {
        cancelled = true;
        abort.abort();
        unsubscribe?.();
        localEngine?.dispose();
        if (engine === localEngine) engine = null;
      };
    },
  );

  onSettled(() => {
    const measure = () => setWidth(viewport.clientWidth);
    const observer = new ResizeObserver(measure);
    observer.observe(viewport);
    measure();
    setCanFullscreen(typeof root.requestFullscreen === "function" && document.fullscreenEnabled);
    const visibilityChanged = () => {
      if (document.hidden) {
        requestedPlay = false;
        engine?.pause();
      }
    };
    const fullscreenChanged = () => setFullscreen(document.fullscreenElement === root);
    root.addEventListener("terma:play", playRequested);
    document.addEventListener("visibilitychange", visibilityChanged);
    document.addEventListener("fullscreenchange", fullscreenChanged);
    return () => {
      clearTimeout(messageTimer);
      observer.disconnect();
      root.removeEventListener("terma:play", playRequested);
      document.removeEventListener("visibilitychange", visibilityChanged);
      document.removeEventListener("fullscreenchange", fullscreenChanged);
    };
  });

  return (
    <div class="terma-player" data-player="" ref={root} tabindex={0} role="region" aria-label="Interactive Terma terminal replay" aria-description="Space or K: play or pause. Left and right arrows: seek five seconds. Home and End: start and end. F: fullscreen." onKeyDown={onKeyDown}>
      <div class="tp-titlebar">
        <span class="tp-terminal-mark" aria-hidden="true">&gt;_</span>
        <span class="tp-title">terma<span class="tp-title-separator">/</span>replay</span>
        <span class="tp-replay-label"><span class="tp-status-dot" />recorded workspace</span>
        <Show when={fitSize() < 14}>
          <button type="button" class="tp-zoom" onClick={() => setZoomed(value => !value)}>{zoomed() ? "Fit" : "Zoom"}</button>
        </Show>
        <button type="button" class="tp-icon-button tp-fullscreen" onClick={() => void toggleFullscreen()} disabled={!canFullscreen()} aria-label={fullscreen() ? "Exit fullscreen" : "Enter fullscreen"} title={fullscreen() ? "Exit fullscreen (F)" : "Fullscreen (F)"}>
          <Icon name={fullscreen() ? "exit" : "fullscreen"} />
        </button>
      </div>

      <div class="tp-viewport" ref={viewport} tabindex={0} aria-label="Terminal output. Use Shift and arrow keys to scroll." aria-busy={loading() ? "true" : "false"}>
        <Show when={replay()} fallback={
          <div class="tp-placeholder">
            <Show when={error()} fallback={<><span class="tp-placeholder-mark" aria-hidden="true">&gt;_</span><span role="status">Loading the terminal replay…</span></>}>
              <span class="tp-placeholder-mark" aria-hidden="true">&gt;_</span>
              <span role="alert">{error()}</span>
              <button type="button" class="tp-retry" onClick={() => setReload(value => value + 1)}><Icon name="retry" />Try again</button>
            </Show>
          </div>
        }>
          <div class="tp-terminal" role="log" aria-label="Recorded terminal output" aria-live="off" style={{ "font-size": `${fontSize()}px`, "min-height": `${(replay()?.rows ?? 1) * 1.3}em`, "min-width": `${replay()?.cols ?? 1}ch` }}>
            <For each={frame()?.lines} keyed={false}>{line =>
              <div class="tp-line"><For each={line()} keyed={false}>{run => <span style={runStyle(run())}>{run().text}</span>}</For>{line().length === 0 ? "\u00a0" : ""}</div>
            }</For>
          </div>
        </Show>
      </div>

      <div class="tp-transport">
        <div class="tp-scrubber" style={{ "--tp-progress": `${progress()}%` }}>
          <input class="tp-range" type="range" min="0" max={replay()?.durationMs ?? 1} step="1" value={state().positionMs} onInput={event => engine?.seek(event.currentTarget.valueAsNumber)} disabled={!replay()} aria-label="Replay position" aria-valuetext={`${clockLabel(state().positionMs)} of ${clockLabel(replay()?.durationMs ?? 0)}`} />
          <div class="tp-step-ticks" aria-hidden="true"><For each={replay()?.steps}>{item => <span style={{ left: `${item.atMs / (replay()?.durationMs ?? 1) * 100}%` }} />}</For></div>
        </div>
        <div class="tp-controls">
          <button type="button" class="tp-play" onClick={togglePlayback} disabled={!replay()} aria-label={state().playing ? "Pause replay" : state().positionMs >= (replay()?.durationMs ?? Infinity) ? "Replay from the start" : "Play replay"} title="Play / pause (Space)">
            <Icon name={state().playing ? "pause" : "play"} /><span>{state().playing ? "Pause" : "Play"}</span>
          </button>
          <div class="tp-step-controls">
            <button type="button" class="tp-icon-button" onClick={() => moveStep(-1)} disabled={!replay() || state().stepIndex === 0} aria-label="Previous action" title="Previous action"><Icon name="previous" /></button>
            <button type="button" class="tp-icon-button" onClick={() => moveStep(1)} disabled={!replay() || state().stepIndex >= (replay()?.steps.length ?? 0) - 1} aria-label="Next action" title="Next action"><Icon name="next" /></button>
          </div>
          <span class="tp-time"><span>{clockLabel(state().positionMs)}</span><span class="tp-time-divider">/</span>{clockLabel(replay()?.durationMs ?? 0)}</span>
          <label class="tp-speed"><span class="tp-sr-only">Playback speed</span><select value={state().speed} onChange={event => engine?.setSpeed(Number(event.currentTarget.value))} disabled={!replay()}><option value="0.5">0.5×</option><option value="1">1×</option><option value="1.5">1.5×</option><option value="2">2×</option></select></label>
        </div>
      </div>

      <div class="tp-actions" aria-label="Replay actions">
        <div class="tp-action-heading"><span>Action trace</span><span>{replay() ? `${String(state().stepIndex + 1).padStart(2, "0")} / ${String(replay()!.steps.length).padStart(2, "0")}` : "— / —"}</span></div>
        <div class="tp-step-list"><For each={replay()?.steps}>{(item, index) => <button type="button" class="tp-step" aria-current={state().stepIndex === index() ? "step" : undefined} onClick={() => selectStep(index())}><span class="tp-step-number">{String(index() + 1).padStart(2, "0")}</span>{item.title}</button>}</For></div>
        <div class="tp-inspector">
          <div class="tp-command-row"><code class="tp-command">{step()?.command || (loading() ? "Loading action trace…" : "No command selected")}</code><button type="button" class="tp-icon-button tp-copy" disabled={!step()?.command} aria-label="Copy action command" title="Copy command" onClick={() => void copyCommand()}><Icon name="copy" /></button></div>
          <p class="tp-verification"><span class="tp-verification-label">Verification</span>{step()?.detail || "Select an action to inspect its command and result."}</p>
        </div>
      </div>
      <div class="tp-footnote"><span>Recorded output. No commands run here.</span><span class="tp-notice" role="status" aria-live="polite">{notice()}</span></div>
    </div>
  );
}
