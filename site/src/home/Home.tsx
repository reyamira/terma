import { ArrowDown, ArrowRight, ArrowUpRight, Play } from '@lucide/solid'
import { createSignal } from 'solid-js'
import Recipes from './Recipes'
import { examples, prompts, setup } from './workflows'
import './home.css'

export default function Home() {
  let film!: HTMLVideoElement
  const [playbackNotice, setPlaybackNotice] = createSignal('')
  const [started, setStarted] = createSignal(false)

  async function playFilm(event: MouseEvent) {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    if (event.currentTarget instanceof HTMLAnchorElement && event.currentTarget.hash !== '#demo') {
      event.preventDefault()
    } else if (location.hash === '#demo') {
      film.scrollIntoView({ block: 'center' })
    }
    setStarted(true)
    try {
      await film.play()
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return
      setPlaybackNotice('Playback did not start. Use the video’s Play control to try again.')
    }
  }

  return (
    <div class="home">
      <section class="hero" aria-labelledby="headline">
        <div>
          <p class="eyebrow">Programmable terminal workspaces</p>
          <h1 id="headline">The terminal<br />built for <span>agents<svg aria-hidden="true" viewBox="0 0 300 20" preserveAspectRatio="none"><path d="M1 14C47 4 185-5 295 6L300 11Q144 9 5 20Z" /></svg></span>.</h1>
          <p class="lede">Terma gives AI agents a persistent workspace to run interactive apps, work across panes, and verify what changed on screen. Join the same session anytime.</p>
          <div class="actions">
            <a class="button primary" href="#install">Get started <ArrowDown size={20} aria-hidden="true" /></a>
            <a class="button" href="#demo" onClick={playFilm}>
              <Play size={18} fill="currentColor" aria-hidden="true" />Watch film
            </a>
          </div>
          <p class="fine">macOS &amp; Linux <span>·</span> CLI &amp; MCP <span>·</span> MIT license</p>
        </div>
        <div class="artwork"><img src="/assets/terminal.webp" width="1280" height="960" fetchpriority="high" alt="An ink-drawn terminal smiling in orange pixels beside a coiled keyboard cable." /></div>
      </section>
      <section id="demo" aria-labelledby="demo-title">
        <div class="demo-heading">
          <h2 id="demo-title">“Why won’t Orbit change themes?”</h2>
          <p class="fine">1 min 16 sec <span>·</span> Recorded with Terma</p>
        </div>
        <div class="film-stage">
          <video
            ref={film}
            class="demo-film"
            src="/replays/orbit.mp4"
            poster="/replays/orbit.webp"
            width="1920"
            height="1080"
            preload="none"
            playsinline
            controls={started()}
            aria-label="Claude Code fixes Orbit’s theme switcher with Terma"
            aria-describedby="film-caption"
            onPlay={() => setPlaybackNotice('')}
          >
            <a href="/replays/orbit.mp4">Download the film</a> or read the film description below.
          </video>
          <a hidden={started()} class="film-play" href="/replays/orbit.mp4" onClick={playFilm} aria-label="Play the Orbit film">
            <span><Play fill="currentColor" aria-hidden="true" /></span>
          </a>
        </div>
        <p class="film-notice" role="status" hidden={!playbackNotice()}>{playbackNotice()}</p>
        <div class="caption"><span id="film-caption">Claude Code on the left, Orbit on the right. Edited for time. Keyboard and click sounds only.</span><a href="/docs/workspace-replay/">Explore the workspace replay <ArrowRight size={16} aria-hidden="true" /></a></div>
        <details class="film-description">
          <summary>Read the film description</summary>
          <ol>
            <li>Someone types a request in Claude Code: “Orbit stays dark when I pick Dawn. Can you fix it?”</li>
            <li>Claude Code runs <code>terma start orbit</code> in its shell. A second terminal shows Orbit’s dark task board.</li>
            <li>Claude Code opens Settings, selects Dawn, and applies it. Orbit shows <code>Selected: Dawn</code> but <code>Applied: Midnight</code>.</li>
            <li>Claude Code reads <code>themes.json</code>, changes Dawn’s mapping from Midnight to Dawn, and restarts Orbit.</li>
            <li>It repeats the same steps. Orbit switches to light colors and shows <code>Applied: Dawn</code>. Claude Code returns to the board and reports the fix.</li>
          </ol>
          <p>We replayed both recorded terminal sessions side by side on a private desktop. No shell or agent runs in your browser.</p>
          <p>The documentation expands the example into a shared workspace, with Vim notes beside Orbit and inspectable commands and controls.</p>
        </details>
      </section>
      <section class="features" aria-label="What Terma does">
        <a href="/docs/sessions/"><span class="illustration" aria-hidden="true"><svg viewBox="0 0 56 44"><rect x="2" y="2" width="52" height="40" rx="5"/><path d="m10 14 9 8-9 8"/><path class="accent" d="M25 30h15"/></svg></span><h2>Operate <ArrowUpRight size={21} aria-hidden="true" /></h2><p>Read the screen an app actually draws. Send a key, click a menu, or answer a prompt.</p></a>
        <a href="/docs/workspaces/"><span class="illustration" aria-hidden="true"><svg viewBox="0 0 56 44"><rect x="2" y="2" width="52" height="40" rx="5"/><path d="M30 2v40"/><path class="accent" d="M30 22h24"/></svg></span><h2>Orchestrate <ArrowUpRight size={21} aria-hidden="true" /></h2><p>Keep tools running across turns. Give each task a pane without taking focus from your editor.</p></a>
        <a href="/docs/typescript-client/"><span class="illustration" aria-hidden="true"><svg viewBox="0 0 56 44"><rect x="2" y="2" width="52" height="40" rx="5"/><path d="M10 14h14M10 22h9M10 30h14"/><path class="accent" d="m27 23 6 6 13-14"/></svg></span><h2>Verify <ArrowUpRight size={21} aria-hidden="true" /></h2><p>Wait for the result, not a timer. Turn an interaction into a test and keep evidence if it fails.</p></a>
      </section>
      <section class="split" id="install">
        <div><p class="eyebrow">Get started</p><h2>Connect your agent.</h2><p>One executable includes the CLI, MCP server, and test driver. Install it once, then choose how your agent connects.</p><a class="more" href="/docs/">Explore the docs <ArrowRight size={18} aria-hidden="true" /></a></div>
        <Recipes label="Setup instructions" items={setup} />
      </section>
      <section class="split" id="agents">
        <div><p class="eyebrow">For agents</p><h2>Hand off the right task.</h2><p>Running a build? Use the shell. Checking whether a menu still fits at 80 columns? Use Terma. Copy a prompt into your agent chat or AGENTS.md.</p><a class="more" href="/agents/">Get the agent skill and instructions <ArrowRight size={18} aria-hidden="true" /></a></div>
        <Recipes label="Agent starting point" items={prompts} />
      </section>
      <section class="split" id="examples">
        <div><p class="eyebrow">Examples</p><h2>Put it to work.</h2><p>Pair with an agent, test a terminal interface, or capture a session for someone else to review.</p><a class="more" href="/docs/tape-scripting/">Script a repeatable task <ArrowRight size={18} aria-hidden="true" /></a></div>
        <Recipes label="Terminal workflows" items={examples} />
      </section>
      <aside class="origin"><img src="/assets/mark.svg" width="68" height="62" alt="" /><div><h2>Built on Terminal Control.</h2>
        <p>Terma started with <a href="https://github.com/anomalyco/terminal-control">Terminal Control</a> by Kit Langton and contributors. Thank you for the foundation. Reyamira now maintains Terma independently.</p></div>
      </aside>
    </div>
  )
}
