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
export type Control = {
  id: string
  role: string
  label: string
  focused: boolean
  disabled: boolean
  actions: string[]
}
export type ToolCall = { name: string; arguments: Record<string, unknown> }
export type Step = {
  atMs: number
  title: string
  detail: string
  pane: number
  command: string
  mcp: ToolCall[]
  controls: Control[]
}
export type Replay = {
  version: 2
  cols: number
  rows: number
  durationMs: number
  frames: Frame[]
  steps: Step[]
}
