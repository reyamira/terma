// bun site/scripts/capture-orbit.ts [path/to/terma]
// Only publish the reviewed snapshots. The recording, shell history and app files stay private.
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import { strict as assert } from 'node:assert'
import type { Control, Replay, ToolCall } from '../src/player/format.ts'
import { parseReplay } from '../src/player/engine.ts'
import { exportFrame } from './replay-frame.ts'

const terma = process.argv[2] ? resolve(process.argv[2]) : 'terma'
const cwd = mkdtempSync(resolve(tmpdir(), 'orbit-'))
const recording = resolve(cwd, 'orbit.terma')
const env = {
  PATH: process.env.PATH, HOME: cwd, TERMA_RUNTIME_DIR: resolve(cwd, 'run'),
  SHELL: '/bin/bash', PS1: '[\\#] $ ', TERM: 'xterm-256color', LC_ALL: 'C.UTF-8',
}
const name = 'orbit'
const replay: Replay = { version: 2, cols: 84, rows: 20, durationMs: 0, frames: [], steps: [] }

function cli(...args: string[]) {
  const result = spawnSync(terma, args, { cwd, env, encoding: 'utf8', timeout: 10_000, maxBuffer: 4 * 1024 * 1024 })
  if (result.error || result.status !== 0) throw new Error(`terma ${args.join(' ')}: ${result.error?.message ?? result.stderr}`)
  return result.stdout
}

// Keep commands and equivalent MCP arguments together. Never replay raw terminal input on the site.
const commands: string[] = []
const calls: ToolCall[] = []
function operation(argv: string[], tool: string, args: Record<string, unknown> = {}) {
  const quote = (s: string) => /^[\w.:/-]+$/.test(s) ? s : `'${s.replaceAll("'", "'\\''")}'`
  commands.push(['terma', ...argv].map(quote).join(' '))
  calls.push({ name: tool, arguments: { name, ...args } })
  return cli(...argv)
}

type Pane = { id: number; active: boolean; cols: number }
function capture() {
  mkdirSync(env.TERMA_RUNTIME_DIR, { mode: 0o700 })
  symlinkSync(resolve(import.meta.dir, '../orbit/orbit.ts'), resolve(cwd, 'orbit.ts'))
  writeFileSync(resolve(cwd, 'themes.json'), '{\n  "Midnight": "Midnight",\n  "Dawn": "Midnight"\n}\n')
  writeFileSync(resolve(cwd, 'brief.md'), `# Orbit / 042

## Theme switcher

Choosing Dawn leaves
the board dark.

## Request

- Find the cause
- Fix the mapping
- Check the board

## Handoff

Keep this file open.
`)
  // The outer PTY is the human's terminal. Keep a real unsaved Vim buffer selected throughout.
  cli('start', 'viewer', '--cols', String(replay.cols), '--rows', String(replay.rows), '--', terma,
    'run', name, '--host', 'opentui', '--record', recording, '--cwd', cwd, '--tab-position', 'top', '--',
    // Vim's paired color queries would trigger the OpenTUI handshake and insert its response as keystrokes.
    'vim', '-Nu', 'NONE', '-n', '-i', 'NONE', '-N', '--cmd', 'set t_RF= t_RB=', '-c', 'set laststatus=2 statusline=%f%m nowrap noruler noshowmode',
    '-c', 'syntax on', '-c', 'set filetype=markdown', '-c', 'call append("$", "Leave Dawn active.")', 'brief.md')
  cli('wait', 'viewer', 'Leave Dawn active.')
  cli('windows', name, '--json')
  const [editor]: Pane[] = JSON.parse(cli('panes', name, '--window', 'main', '--json'))
  assert(editor?.active)
  cli('layout', name, '--grid', '2x1', '--', '/bin/bash', '--norc', '--noprofile', '-i')
  const panes: Pane[] = JSON.parse(cli('panes', name, '--json'))
  const agent = panes.find(p => p.id !== editor.id)!
  const pane = agent.id
  const target = [name, '--pane', String(pane)]
  cli('resize-pane', ...target, '--direction', 'left', '--cells', String(58 - agent.cols))
  cli('wait', ...target, '$')
  const original = cli('show', name, '--pane', String(editor.id))
  assert(original.includes('# Orbit / 042') && original.includes('brief.md[+]') && original.includes('Leave Dawn active.'), original)

  function interact(text: string, waitFor: string, enter = true) {
    const input = [{ type: 'text', text }, ...(enter ? [{ type: 'key', key: 'enter' }] : [])]
    operation(['interact', ...target, `text:${text}`, ...(enter ? ['enter'] : []), '--wait-for', waitFor],
      'interact', { pane, input, waitFor })
  }
  function activate(label: string, text: string) {
    operation(['act', name, 'activate', '--pane', String(pane), '--role', 'button', '--label', label],
      'semantic_action', { pane, action: 'activate', selector: { role: 'button', name: label } })
    operation(['wait', ...target, text], 'wait_for_text', { pane, text })
  }
  function snapshot(): Control[] {
    const { nodes } = JSON.parse(operation(['show', ...target, '--format', 'semantic'], 'get_semantic_snapshot', { pane })) as { nodes: Control[] }
    return nodes.filter(node => node.label).map(({ id, role, label, focused, disabled, actions = [] }) =>
      ({ id, role, label, focused, disabled, actions }))
  }
  // Use the real marker frames, with edited reading time instead of build-machine latency.
  function chapter(title: string, detail: string, cue: string, nextControl: string | null, holdMs = 3400) {
    const controls = nextControl ? snapshot() : []
    if (nextControl) assert(controls.some(c => c.label === nextControl && c.actions.includes('activate')), `Missing ${nextControl}`)
    const marker = `step-${replay.steps.length}`
    cli('mark', name, marker)
    const terminal = JSON.parse(cli('show', '--recording', recording, '--at-marker', marker, '--format', 'json'))
    assert(terminal.cols === replay.cols && terminal.rows === replay.rows)
    const atMs = replay.durationMs
    const frame = exportFrame(terminal, atMs)
    const screen = frame.lines.map(line => line.map(run => run.text).join('')).join('\n')
    assert(screen.includes(cue) && screen.includes('brief.md[+]') && !screen.includes(cwd), `Unexpected frame at ${title}:\n${screen}`)
    replay.frames.push(frame)
    replay.steps.push({ atMs, title, detail, pane, command: commands.splice(0).join('\n'), mcp: calls.splice(0), controls })
    replay.durationMs += holdMs
  }

  operation(['panes', name, '--json'], 'list_panes')
  interact('bun orbit.ts', 'Task board')
  chapter('Meet Orbit', 'I opened Orbit beside your unsaved notes. I’ll use the app pane and leave Vim focused.', 'Theme: Midnight', 'Settings', 4200)
  activate('Settings', 'Selected: Midnight')
  chapter('Find the switch', 'I opened Settings by name. Orbit offers two themes, and Midnight is selected.', 'Selected: Midnight', 'Dawn')
  activate('Dawn', 'Selected: Dawn')
  chapter('Choose Dawn', 'I selected Dawn. The selection changed, but I still need to apply it.', 'Selected: Dawn', 'Apply', 2800)
  activate('Apply', 'Applied: Midnight')
  chapter('Reproduce', 'Orbit accepted Apply but still reports Midnight. The board should have switched to a light palette.', 'Applied: Midnight', 'Tasks', 4200)
  // Leaving the alternate screen restores the old prompt before Bash accepts input.
  interact('q', '[2] $', false)
  interact('cat themes.json', '"Dawn": "Midnight"')
  chapter('Trace the bug', 'I checked the theme map. Both choices point to Midnight, so Dawn can never take effect.', '"Dawn": "Midnight"', null, 3900)
  interact('sed -i.bak /Dawn/s/Midnight/Dawn/ themes.json && cat themes.json', '"Dawn": "Dawn"')
  assert.equal(JSON.parse(readFileSync(resolve(cwd, 'themes.json'), 'utf8')).Dawn, 'Dawn')
  chapter('Fix the map', 'I changed just the Dawn entry. It now points to the light palette.', '"Dawn": "Dawn"', null)
  interact('bun orbit.ts', 'Task board')
  chapter('Reopen Orbit', 'I restarted only Orbit. It starts in Midnight again, so I can repeat the same test.', 'Theme: Midnight', 'Settings', 2900)
  activate('Settings', 'Selected: Midnight')
  chapter('Check settings', 'I found the theme controls again in the new app instance.', 'Selected: Midnight', 'Dawn', 2100)
  activate('Dawn', 'Selected: Dawn')
  chapter('Retry Dawn', 'I chose Dawn again. This is the same selection that failed before.', 'Selected: Dawn', 'Apply', 2400)
  activate('Apply', 'Applied: Dawn')
  chapter('Verify', 'This time the screen turned light and Orbit reports Applied: Dawn. The setting took effect.', 'Applied: Dawn', 'Tasks', 3900)
  activate('Tasks', 'Task board')
  const finalPanes: Pane[] = JSON.parse(operation(['panes', name, '--json'], 'list_panes'))
  assert(finalPanes.find(p => p.active)?.id === editor.id)
  assert.equal(cli('show', name, '--pane', String(editor.id)), original)
  chapter('Hand back', 'Dawn is active on the task board. Your notes are still open, unsaved, and focused.', 'Theme: Dawn', 'Settings', 4800)
  parseReplay(replay)
  const output = resolve(import.meta.dir, '../public/replays/orbit.json')
  mkdirSync(resolve(import.meta.dir, '../public/replays'), { recursive: true })
  writeFileSync(output, JSON.stringify(replay))
  console.log(`Captured ${replay.frames.length} workspace frames, ${replay.durationMs / 1000}s edited playback.`)
}

try {
  capture()
} catch (error) {
  console.error(spawnSync(terma, ['show', name], { env, encoding: 'utf8', timeout: 5000 }).stdout)
  throw error
} finally {
  for (const session of [name, 'viewer']) spawnSync(terma, ['stop', session], { env, encoding: 'utf8', timeout: 5000 })
  rmSync(cwd, { recursive: true, force: true })
}
