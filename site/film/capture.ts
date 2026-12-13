// bun site/film/capture.ts target/release/terma
// Capture the real OpenTUI app. Keep the fixture and runtime private and disposable.
import { strict as assert } from "node:assert"
import { spawnSync } from "node:child_process"
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { resolve } from "node:path"

const terma = process.argv[2] ? resolve(process.argv[2]) : "terma"
const cwd = mkdtempSync(resolve(tmpdir(), "orbit-film-"))
const output = resolve(import.meta.dir, "assets")
const env = {
  PATH: process.env.PATH, HOME: cwd, TERMA_RUNTIME_DIR: resolve(cwd, "run"),
  SHELL: "/bin/bash", TERM: "xterm-256color", LC_ALL: "C.UTF-8",
}
const name = "orbit"
let running = false

type Color = { r: number; g: number; b: number }
type Cell = { x: number; y: number; width: number; text: string; background: Color; attributes: { invisible: boolean } }
type Frame = { cols: number; rows: number; cells: Cell[] }

function cli(...args: string[]) {
  const quote = (value: string) => /^[\w./:-]+$/.test(value) ? value : `'${value.replaceAll("'", "'\\''")}'`
  console.log(["terma", ...args].map(quote).join(" "))
  const result = spawnSync(terma, args, { cwd, env, encoding: "utf8", timeout: 10_000, maxBuffer: 8 * 1024 * 1024 })
  if (result.error || result.status !== 0) throw new Error(result.error?.message ?? result.stderr.trim() ?? "Terma failed")
  return result.stdout
}

function start() {
  cli("start", name, "--host", "opentui", "--cols", "58", "--rows", "19", "--", "bun", "orbit.ts")
  running = true
  cli("wait", name, "Task board")
}

function action(action: "focus" | "activate", label: string, cue?: string) {
  cli("act", name, action, "--role", "button", "--label", label)
  if (action === "focus") cli("wait-semantic", name, "focused", "--role", "button", "--label", label)
  if (cue) cli("wait", name, cue)
}

function status(label: string) {
  cli("assert-semantic", name, "available", "--role", "status", "--label", label)
  console.log(`Verified semantic status: ${label}`)
}

function capture(file: string, cue: string, theme: "Midnight" | "Dawn" = "Midnight") {
  const frame: Frame = JSON.parse(cli("show", name, "--format", "json", "--settle-ms", "50", "--deadline-ms", "1000"))
  assert.equal(frame.cols, 58)
  assert.equal(frame.rows, 19)
  const lines = Array.from({ length: 19 }, () => Array<string>(58).fill(" "))
  for (const cell of frame.cells) {
    if (cell.width && !cell.attributes.invisible) lines[cell.y]![cell.x] = cell.text || " "
    if (cell.text && !cell.attributes.invisible) assert.equal(cell.width, 1, "Orbit text must occupy one cell")
  }
  const text = lines.map(line => line.join("")).join("\n")
  assert(text.includes(cue), `${file}: missing ${cue}\n${text}`)
  assert(text.includes(`Theme: ${theme}`), `${file}: wrong theme\n${text}`)
  const background = theme === "Dawn" ? { r: 255, g: 245, b: 223 } : { r: 16, g: 24, b: 39 }
  const body = frame.cells.find(cell => cell.x === 56 && cell.y === 14)
  assert.deepEqual(body?.background, background, `${file}: wrong visible palette`)

  const path = resolve(output, `${file}.svg`)
  cli("save", name, "--format", "svg", "--out", path, "--cell-width", "20", "--cell-height", "40", "--padding", "0", "--font-family", "monospace", "--hide-cursor")
  // Terma draws box glyphs as paths. Pin each captured text cell to its real grid width.
  // Generic local monospace works in SVG <img> without external or embedded font requests.
  const svg = readFileSync(path, "utf8")
    .replace('rx="10"', 'rx="0"')
    .replaceAll('<rect ', '<rect shape-rendering="crispEdges" ')
    .replace(/font-size="[^"]+"/, 'font-size="33"')
    .replace(/<text /g, '<text textLength="20" lengthAdjust="spacingAndGlyphs" ')
  assert(svg.includes('viewBox="0 0 1160 760"'), `${file}: wrong SVG viewport`)
  writeFileSync(path, svg)
  console.log(`Saved ${path}`)
}

try {
  mkdirSync(env.TERMA_RUNTIME_DIR, { mode: 0o700 })
  mkdirSync(output, { recursive: true })
  for (const file of ["mark.svg", "inter-tight.woff2", "ibm-plex-mono.woff2"]) {
    copyFileSync(resolve(import.meta.dir, "../public/assets", file), resolve(output, file))
  }
  symlinkSync(resolve(import.meta.dir, "../orbit/orbit.ts"), resolve(cwd, "orbit.ts"))
  writeFileSync(resolve(cwd, "themes.json"), '{\n  "Midnight": "Midnight",\n  "Dawn": "Midnight"\n}\n')

  start()
  capture("board", "Task board")
  action("focus", "Settings")
  capture("settings-focus", "Task board")
  action("activate", "Settings", "Selected: Midnight")
  status("Current: Midnight")
  capture("settings", "Selected: Midnight")
  action("focus", "Dawn")
  capture("dawn-focus", "Selected: Midnight")
  action("activate", "Dawn", "Selected: Dawn")
  capture("selected", "Selected: Dawn")
  action("focus", "Apply")
  capture("apply-focus", "Selected: Dawn")
  action("activate", "Apply", "Applied: Midnight")
  status("Applied: Midnight")
  capture("failed", "Applied: Midnight")

  cli("stop", name)
  running = false
  writeFileSync(resolve(cwd, "themes.json"), '{\n  "Midnight": "Midnight",\n  "Dawn": "Dawn"\n}\n')
  assert.equal(JSON.parse(readFileSync(resolve(cwd, "themes.json"), "utf8")).Dawn, "Dawn")
  console.log('Fixed themes.json: "Dawn": "Dawn"')
  start()
  action("activate", "Settings", "Selected: Midnight")
  action("activate", "Dawn", "Selected: Dawn")
  action("activate", "Apply", "Applied: Dawn")
  status("Applied: Dawn")
  capture("fixed", "Applied: Dawn", "Dawn")
  action("activate", "Tasks", "Task board")
  capture("light-board", "Task board", "Dawn")

  // Check both choices after the repair, then leave the last observed board in Dawn.
  action("activate", "Settings", "Selected: Dawn")
  action("activate", "Midnight", "Selected: Midnight")
  action("activate", "Apply", "Applied: Midnight")
  status("Applied: Midnight")
  action("activate", "Tasks", "Task board")
  capture("dark-board", "Task board")
  action("activate", "Settings", "Selected: Midnight")
  action("activate", "Dawn", "Selected: Dawn")
  action("activate", "Apply", "Applied: Dawn")
  status("Applied: Dawn")
  action("activate", "Tasks", "Task board")
  assert(cli("show", name).includes("Theme: Dawn"))
  console.log("Verified repaired Dawn board, Midnight board, then Dawn board.")
} catch (error) {
  if (running) console.error(cli("show", name))
  throw error
} finally {
  if (running) spawnSync(terma, ["stop", name], { cwd, env, encoding: "utf8", timeout: 5000 })
  rmSync(cwd, { recursive: true, force: true })
}
