import { For, Show, createEffect, createMemo, createSignal, createUniqueId, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Braces, CircleDot, ListTree, Maximize, Minimize, Monitor, Pause, Play, RotateCcw, SkipBack, SkipForward, Terminal, ZoomIn, ZoomOut } from "@lucide/solid";
import type { Replay, Run } from "./format";
import { INITIAL_PLAYBACK_STATE, PlaybackEngine, parseReplay } from "./engine";
import CopyButton from "../theme/CopyButton";
import "./player.css";

const PERSPECTIVES = [
  { id: "screen", label: "Screen", icon: Monitor },
  { id: "semantics", label: "Semantics", icon: ListTree },
  { id: "cli", label: "CLI", icon: Terminal },
  { id: "mcp", label: "MCP", icon: Braces },
] as const;
type Perspective = typeof PERSPECTIVES[number]["id"];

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
  const id = createUniqueId();
  const [perspective, setPerspective] = createSignal<Perspective>("screen");
  const [replay, setReplay] = createSignal<Replay | null>(null);
  const [state, setState] = createSignal(INITIAL_PLAYBACK_STATE);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal("");
  const [reload, setReload] = createSignal(0);
  const [notice, setNotice] = createSignal("");
  const [width, setWidth] = createSignal(0);
  const [height, setHeight] = createSignal(0);
  const [zoomed, setZoomed] = createSignal(false);
  const [fullscreen, setFullscreen] = createSignal(false);
  const [canFullscreen, setCanFullscreen] = createSignal(false);
  const frame = createMemo(() => replay()?.frames[state().frameIndex]);
  const step = createMemo(() => replay()?.steps[state().stepIndex]);
  const progress = createMemo(() => replay() ? state().positionMs / replay()!.durationMs * 100 : 0);
  const fitSize = createMemo(() => {
    const maxSize = fullscreen() && height()
      ? Math.min(20, (height() - 32) / ((replay()?.rows ?? 20) * 1.3))
      : 15;
    return width() ? Math.min(maxSize, (width() - 32) / ((replay()?.cols ?? 84) * 0.61)) : maxSize;
  });
  const fontSize = () => zoomed() ? Math.max(16, fitSize()) : fitSize();
  const mcpJson = createMemo(() => perspective() === "mcp" && step() ? JSON.stringify(step()!.mcp, null, 2) : "");

  createEffect(() => [step(), perspective(), width()] as const, () => {
    const list = root.querySelector<HTMLElement>(".tp-step-list");
    const current = list?.querySelector<HTMLElement>('[aria-current="step"]');
    if (list && current && list.scrollWidth > list.clientWidth) {
      list.scrollLeft = current.offsetLeft - (list.clientWidth - current.offsetWidth) / 2;
    }
    const panel = root.querySelector<HTMLElement>(".tp-perspective-panel");
    if (panel) panel.scrollTop = 0;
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

  function onPerspectiveKey(event: KeyboardEvent, index: number) {
    let next: number;
    switch (event.key) {
      case "ArrowLeft": next = (index + PERSPECTIVES.length - 1) % PERSPECTIVES.length; break;
      case "ArrowRight": next = (index + 1) % PERSPECTIVES.length; break;
      case "Home": next = 0; break;
      case "End": next = PERSPECTIVES.length - 1; break;
      default: return;
    }
    event.preventDefault();
    setPerspective(PERSPECTIVES[next].id);
    event.currentTarget instanceof HTMLElement && event.currentTarget.parentElement
      ?.querySelector<HTMLButtonElement>(`[data-perspective="${PERSPECTIVES[next].id}"]`)?.focus();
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
        (event.target instanceof Element && event.target.closest("button, input, select, textarea, a, [contenteditable], [role=tabpanel]"))) return;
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
    const measure = () => {
      setWidth(viewport.clientWidth);
      setHeight(viewport.clientHeight);
    };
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
      <header class="tp-titlebar">
        <span class="tp-terminal-mark" aria-hidden="true"><Terminal /></span>
        <span class="tp-title">terma<span class="tp-title-separator">/</span><span class="tp-workspace-title">workspace replay</span></span>
        <span class="tp-replay-label"><span class="tp-status-dot" />Recorded</span>
        <div class="tp-window-controls">
          <Show when={fitSize() < 16}>
            <button type="button" class="tp-icon-button" onClick={() => setZoomed(value => !value)} aria-label={zoomed() ? "Fit workspace" : "Enlarge terminal text"} aria-pressed={zoomed() ? "true" : "false"} data-tooltip={zoomed() ? "Fit workspace" : "Enlarge text"} data-side="below" data-align="end">
              <Show when={zoomed()} fallback={<ZoomIn aria-hidden="true" />}><ZoomOut aria-hidden="true" /></Show>
            </button>
          </Show>
          <button type="button" class="tp-icon-button" onClick={() => void toggleFullscreen()} disabled={!canFullscreen()} aria-label={fullscreen() ? "Exit fullscreen" : "Enter fullscreen"} data-tooltip={fullscreen() ? "Exit fullscreen (F)" : "Fullscreen (F)"} data-side="below" data-align="end">
            <Show when={fullscreen()} fallback={<Maximize aria-hidden="true" />}><Minimize aria-hidden="true" /></Show>
          </button>
        </div>
      </header>

      <div class="tp-viewport" ref={viewport} tabindex={0} aria-label="Recorded terminal output. Scroll to inspect the workspace." aria-busy={loading() ? "true" : "false"} style={{ "--tp-terminal-height": `${(replay()?.rows ?? 20) * 1.3 * fontSize() + 32}px` }}>
        <Show when={replay()} fallback={
          <div class="tp-placeholder">
            <span class="tp-placeholder-mark" aria-hidden="true"><Terminal /></span>
            <Show when={error()} fallback={<span role="status">Loading the workspace…</span>}>
              <span role="alert">{error()}</span>
              <button type="button" class="tp-retry" onClick={() => setReload(value => value + 1)}><RotateCcw aria-hidden="true" />Try again</button>
            </Show>
          </div>
        }>
          <div class="tp-terminal" role="log" aria-label="Recorded terminal screen" aria-live="off" style={{ "font-size": `${fontSize()}px`, "min-height": `${(replay()?.rows ?? 20) * 1.3}em`, "min-width": `${replay()?.cols ?? 84}ch` }}>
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
          <button type="button" class="tp-play" onClick={togglePlayback} disabled={!replay()} aria-label={state().playing ? "Pause replay" : state().positionMs >= (replay()?.durationMs ?? Infinity) ? "Replay from the start" : "Play replay"} data-tooltip={state().playing ? "Pause (Space / K)" : "Play (Space / K)"} data-align="start">
            <Show when={state().playing} fallback={<Show when={state().positionMs >= (replay()?.durationMs ?? Infinity)} fallback={<Play aria-hidden="true" />}><RotateCcw aria-hidden="true" /></Show>}><Pause aria-hidden="true" /></Show>
            <span>{state().playing ? "Pause" : state().positionMs >= (replay()?.durationMs ?? Infinity) ? "Replay" : "Play"}</span>
          </button>
          <div class="tp-step-controls">
            <button type="button" class="tp-icon-button" onClick={() => moveStep(-1)} disabled={!replay() || state().stepIndex === 0} aria-label="Previous chapter" data-tooltip="Previous chapter"><SkipBack aria-hidden="true" /></button>
            <button type="button" class="tp-icon-button" onClick={() => moveStep(1)} disabled={!replay() || state().stepIndex >= (replay()?.steps.length ?? 0) - 1} aria-label="Next chapter" data-tooltip="Next chapter"><SkipForward aria-hidden="true" /></button>
          </div>
          <span class="tp-time"><span>{clockLabel(state().positionMs)}</span><span class="tp-time-divider">/</span>{clockLabel(replay()?.durationMs ?? 0)}</span>
          <span class="tp-playback-label">{state().playing ? "Playing" : state().positionMs >= (replay()?.durationMs ?? Infinity) ? "Complete" : "Paused"}</span>
          <label class="tp-speed"><span class="tp-sr-only">Playback speed</span><select value={state().speed} onChange={event => engine?.setSpeed(Number(event.currentTarget.value))} disabled={!replay()}><option value="0.5">0.5×</option><option value="1">1×</option><option value="1.5">1.5×</option><option value="2">2×</option></select></label>
        </div>
      </div>

      <div class="tp-evidence">
      <nav class="tp-chapters" aria-label="Replay chapters">
        <div class="tp-chapter-heading"><span>Follow the agent</span><span>{replay() ? `${String(state().stepIndex + 1).padStart(2, "0")} / ${String(replay()!.steps.length).padStart(2, "0")}` : "— / —"}</span></div>
        <div class="tp-step-list"><For each={replay()?.steps}>{(item, index) =>
          <button type="button" class="tp-step" aria-current={state().stepIndex === index() ? "step" : undefined} aria-label={`${index() + 1}. ${item.title}, ${clockLabel(item.atMs)}`} onClick={() => selectStep(index())}>
            <span class="tp-step-number">{String(index() + 1).padStart(2, "0")}</span><span>{item.title}</span>
          </button>
        }</For></div>
      </nav>

      <section class="tp-inspector" aria-label="Inspect this replay step">
        <div class="tp-inspector-bar">
          <div class="tp-perspectives" role="tablist" aria-label="Replay perspective">
            <For each={PERSPECTIVES}>{(item, index) =>
              <button type="button" role="tab" id={`${id}-tab-${item.id}`} aria-controls={`${id}-panel`} aria-selected={perspective() === item.id ? "true" : "false"} tabindex={perspective() === item.id ? 0 : -1} data-perspective={item.id} onClick={() => setPerspective(item.id)} onKeyDown={event => onPerspectiveKey(event, index())}>
                <item.icon aria-hidden="true" /><span>{item.label}</span>
              </button>
            }</For>
          </div>
          <span class="tp-pane-label"><span class="tp-pane-icon" aria-hidden="true" />Pane {step()?.pane ?? "—"}</span>
        </div>
        <div class="tp-perspective-panel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${perspective()}`} tabindex={0}>
          <Show when={perspective() === "screen"}>
            <div class="tp-narration">
              <span class="tp-agent-mark" aria-hidden="true"><CircleDot /></span>
              <div class="tp-agent-note"><span class="tp-content-label">Agent note<span class="tp-note-pane"> / pane {step()?.pane ?? "—"}</span></span><h3>{step()?.title ?? "A workspace, not a video."}</h3><p>{step()?.detail ?? (loading() ? "Loading the recorded session…" : "Choose a chapter to inspect the agent’s work.")}</p></div>
              <span class="tp-note-index" aria-hidden="true">{replay() ? String(state().stepIndex + 1).padStart(2, "0") : "—"}</span>
            </div>
          </Show>
          <Show when={perspective() === "semantics"}>
            <Show when={step()?.controls.length} fallback={
              <div class="tp-empty-state"><ListTree aria-hidden="true" /><div><h3>{loading() ? "Loading semantics…" : "No provider"}</h3><p>{loading() ? "The recorded controls will appear here." : "No semantic provider was recorded for this step. Inspect the screen or CLI instead."}</p></div></div>
            }>
              <div class="tp-content-heading"><span class="tp-content-label">{step()?.controls.length} named controls · recorded snapshot</span><span class="tp-subtle">Actions are not live</span></div>
              <ul class="tp-semantic-list">
                <For each={step()?.controls}>{control =>
                  <li class="tp-semantic-control" data-focused={control.focused ? "" : undefined} data-status={control.role === "status" ? "" : undefined}>
                    <span class="tp-control-role">{control.role}</span>
                    <div class="tp-control-name"><strong>{control.label}</strong><code>{control.id}</code></div>
                    <div class="tp-control-actions">
                      <Show when={control.focused}><span class="tp-control-state">Focused</span></Show>
                      <Show when={control.disabled}><span class="tp-control-state tp-disabled-state">Disabled</span></Show>
                      <For each={control.actions}>{action => <span class="tp-action-name">{action}</span>}</For>
                    </div>
                  </li>
                }</For>
              </ul>
            </Show>
          </Show>
          <Show when={perspective() === "cli"}>
            <div class="tp-code-heading"><span class="tp-content-label">Recorded CLI<span class="tp-subtle"> / pane {step()?.pane ?? "—"}</span></span><Show when={step()?.command}><CopyButton label="Copy CLI commands" text={step()!.command} /></Show></div>
            <pre class="tp-code tp-cli"><code>{step()?.command || (loading() ? "Loading commands…" : "No CLI command for this step.")}</code></pre>
          </Show>
          <Show when={perspective() === "mcp"}>
            <div class="tp-code-heading"><span class="tp-content-label">Equivalent MCP calls<span class="tp-subtle"> / not executed here</span></span><Show when={step()?.mcp.length}><CopyButton label="Copy MCP calls as JSON" text={mcpJson()} /></Show></div>
            <pre class="tp-code"><code>{step()?.mcp.length ? mcpJson() : loading() ? "Loading tool calls…" : "No equivalent MCP call for this step."}</code></pre>
          </Show>
        </div>
      </section>
      </div>
      <footer class="tp-footnote"><span>{notice() || "Recorded session. No commands run here."}</span><span class="tp-keyboard-hint"><kbd>Space</kbd> play / pause</span></footer>
      <span class="tp-sr-only" role="status" aria-live="polite">{notice()}</span>
    </div>
  );
}
