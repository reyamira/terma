// Publish only reviewed, visible terminal text and curated commands. Never raw PTY input.
export type Run = {
  text: string
  fg?: string
  bg?: string
  bold?: boolean
  italic?: boolean
  underline?: boolean
}

export type Frame = { atMs: number; lines: Run[][] }
export type Step = { atMs: number; title: string; detail: string; command: string }
export type Replay = {
  version: 1
  cols: number
  rows: number
  durationMs: number
  frames: Frame[]
  steps: Step[]
}
