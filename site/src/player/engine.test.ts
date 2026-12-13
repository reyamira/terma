import { expect, test } from 'bun:test'
import { parseReplay, PlaybackEngine, type PlaybackClock } from './engine'
import type { Replay } from './format'

const replay: Replay = {
  version: 2, cols: 10, rows: 1, durationMs: 900,
  frames: [
    { atMs: 0, lines: [[{ text: 'Ready' }]] },
    { atMs: 300, lines: [[{ text: 'FAIL' }]] },
    { atMs: 700, lines: [[{ text: 'PASS' }]] },
  ],
  steps: [
    { atMs: 0, title: 'Start', detail: 'Ready', pane: 0, command: 'terma list', controls: [], mcp: [{ name: 'list_sessions', arguments: {} }] },
    { atMs: 750, title: 'Check', detail: 'Passed', pane: 1, command: 'terma show test --pane 1', controls: [], mcp: [{ name: 'get_screen', arguments: { name: 'test', pane: 1 } }] },
  ],
}

test('a chapter uses the most recent screen, including after a backward seek', () => {
  const player = new PlaybackEngine(replay)
  player.selectStep(1)
  expect(player.state).toMatchObject({ frameIndex: 2, stepIndex: 1 })
  player.seek(300)
  expect(player.state).toMatchObject({ frameIndex: 1, stepIndex: 0 })
  player.seek(-1)
  expect(player.state.positionMs).toBe(0)
  expect(replay.steps[player.state.stepIndex]?.mcp[0]?.name).toBe('list_sessions')
})

test('speed changes preserve elapsed time, finishing stops playback, and replay starts at zero', () => {
  let now = 0
  let next: ((time: number) => void) | undefined
  const clock: PlaybackClock = {
    now: () => now,
    request(callback) { next = callback; return 1 },
    cancel() { next = undefined },
  }
  const player = new PlaybackEngine(replay, clock)
  player.play()
  now = 200
  player.setSpeed(2)
  next!(now = 250)
  expect(player.state).toMatchObject({ positionMs: 300, frameIndex: 1 })
  next!(now = 600)
  expect(player.state).toMatchObject({ playing: false, positionMs: 900, frameIndex: 2 })
  player.play()
  expect(player.state).toMatchObject({ playing: true, positionMs: 0, frameIndex: 0 })
  player.dispose()
  expect(next).toBeUndefined()
})

test('reject out-of-order frames and unsafe terminal runs before presentation', () => {
  const frames = [replay.frames[0], replay.frames[2], replay.frames[1]]
  expect(() => parseReplay({ ...replay, frames })).toThrow('valid Terma replay')
  for (const run of [{ text: '\u001b[2J' }, { text: 'label', fg: 'url(https://example.com)' }]) {
    expect(() => parseReplay({ ...replay, frames: [{ atMs: 0, lines: [[run]] }] })).toThrow('valid Terma replay')
  }
})

test('reject incomplete control snapshots and invalid tool arguments before switching views', () => {
  for (const fields of [{ controls: [{ id: 'apply' }] }, { mcp: [{ name: 'get_screen', arguments: null }] }]) {
    expect(() => parseReplay({ ...replay, steps: [{ ...replay.steps[0], ...fields }] })).toThrow('valid Terma replay')
  }
})
