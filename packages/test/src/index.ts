import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process"
import { randomUUID } from "node:crypto"
import { createRequire } from "node:module"
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { createInterface } from "node:readline"

import type {
  NamedSessionArguments, NamedSessionRequest, NamedSessionTool,
} from "./operations.generated.js"

export type {
  JsonValue, NamedSessionArguments, NamedSessionOperations, NamedSessionPayload,
  NamedSessionRequest, NamedSessionTool,
} from "./operations.generated.js"

type NamedSessionRequestParameters = {
  [N in NamedSessionTool]: [name: N, arguments: NamedSessionArguments<N>]
}[NamedSessionTool]

/**
 * Build a named-tool call for an existing MCP transport, not the embedded driver.
 * Arguments stay unchanged. Use a lossless JSON codec when they contain bigint.
 */
export function namedSessionRequest<const R extends NamedSessionRequestParameters>(
  ...request: R
): NamedSessionRequest<R[0]> {
  return { name: request[0], arguments: request[1] } as NamedSessionRequest<R[0]>
}

export type Color = {
  r: number
  g: number
  b: number
}

export type Attributes = {
  bold: boolean
  italic: boolean
  faint: boolean
  invisible: boolean
  strikethrough: boolean
  overline: boolean
  underline: "single" | null
}

export type Cell = {
  x: number
  y: number
  text: string
  width: number
  foreground: Color
  background: Color
  attributes: Attributes
}

export type Cursor = {
  x: number
  y: number
  color: Color
  blinking: boolean
}

export type Frame = {
  version: 1
  cols: number
  rows: number
  foreground: Color
  background: Color
  cursor: Cursor | null
  cells: Cell[]
}

export type ScreenSnapshot = {
  reason: CaptureReason
  frame: Frame
  text: string
  ansi?: Uint8Array
  svg?: string
}

export type CaptureReason = "idle" | "deadline" | "exited" | "outputclosed"

export type CaptureResult = ScreenSnapshot

export type ProcessExit = {
  code: number
  signal: string | null
  success: boolean
}

export type SessionStatus = {
  state: "running" | "exited"
  exit: ProcessExit | null
  cols: number
  rows: number
  cellWidth: number
  cellHeight: number
  idleForMs: number | null
  hasVisibleContent: boolean
  recording: boolean
  logsTruncated: boolean
}

type WireShot = { frame: Frame; text: string; ansi: number[]; svg?: string }

type WireCaptureResult = { reason: CaptureReason; shot: WireShot }

type WireSessionStatus = {
  state: "running" | "exited"
  exit: ProcessExit | null
  cols: number
  rows: number
  cell_width: number
  cell_height: number
  idle_for_ms: number | null
  has_visible_content: boolean
  recording: boolean
  logs_truncated: boolean
}

export type ControlLetter =
  | "a" | "b" | "c" | "d" | "e" | "f" | "g" | "h" | "i"
  | "j" | "k" | "l" | "m" | "n" | "o" | "p" | "q" | "r"
  | "s" | "t" | "u" | "v" | "w" | "x" | "y" | "z"

export type Key =
  | "Enter"
  | "Escape"
  | "ArrowUp"
  | "ArrowDown"
  | "ArrowLeft"
  | "ArrowRight"
  | "Tab"
  | "Shift+Tab"
  | "Backspace"
  | "Delete"
  | "Home"
  | "End"
  | "PageUp"
  | "PageDown"
  | `Control+${Uppercase<ControlLetter>}`

export type Viewport = {
  cols: number
  rows: number
  cellWidth?: number
  cellHeight?: number
}

export type LaunchOptions = {
  command: readonly [string, ...string[]]
  cwd?: string
  record?: string | true | "on-failure"
  recordPointer?: boolean
  viewport?: Viewport
  host?: "opentui"
  color?: "auto" | "always" | "never"
  maxBytes?: number
  env?: Readonly<Record<string, string>>
  inheritEnv?: boolean
}

export type ArtifactOptions = {
  directory: string
  onFailure?: boolean
  /** Automatic semantic matcher failures only. Defaults to the existing full capture. */
  semantic?: "full" | "redacted" | "off"
  includeTranscript?: boolean
  includeRecording?: boolean
}

export type DriverOptions = {
  binaryPath?: string
  cwd?: string
  env?: Record<string, string | undefined>
  artifacts?: false | ArtifactOptions
}

export type WaitOptions = {
  timeoutMs?: number
}

const semanticStates = ["available", "absent", "enabled", "disabled", "focused", "unfocused"] as const
export type SemanticState = typeof semanticStates[number]
export type SemanticAction = "focus" | "activate"

type SemanticIdentity = { role: string; name?: string } | { role?: never; name: string }

type SemanticPosition = { index?: number; last?: false } | { index?: never; last: true }

type SemanticPredicates = SemanticPosition & {
  has?: SemanticRelative
  hasNot?: SemanticRelative
}

type SemanticControl = {
  control: string
  role?: never
  name?: never
  index?: never
  last?: never
  has?: never
  hasNot?: never
  within?: never
}

export type SemanticScope =
  | (SemanticIdentity & SemanticPredicates & { control?: never })
  | SemanticControl

export type SemanticSelector = SemanticIdentity & SemanticPredicates & {
  control?: never
  within?: readonly SemanticScope[]
}

export type SemanticRelative = SemanticSelector | SemanticControl
export type SemanticTarget = string | SemanticSelector
export type SemanticRoleOptions = { name?: string }
export type SemanticFilterOptions = {
  name?: string
  has?: SemanticLocator<SemanticTarget>
  hasNot?: SemanticLocator<SemanticTarget>
}

export type SemanticOptions = {
  element?: number
  deadlineMs?: number
}

export type SemanticReadOptions = {
  deadlineMs?: number
}

/** One snapshot member. Use element explicitly to guard against replacement or reordering. */
export type SemanticItem = {
  control: string
  element: number
  disabled: boolean
  focused: boolean
}

type SemanticQueryResult = {
  pane: number
  count: number
  items?: SemanticItem[]
}

export type SemanticCountMatch = {
  pane: 0
  count: number
}

/** Numeric and boolean observations from a failed immediate assertion. */
export type SemanticObservation =
  | { kind: "count"; count: number }
  | { kind: "absent" }
  | { kind: "present"; element: number; disabled: boolean; focused: boolean }

export type SemanticWaitOptions = WaitOptions & {
  element?: number
}

export type SemanticMatch<
  S extends SemanticState = SemanticState, T extends SemanticTarget = string,
> = S extends "absent"
  ? { state: S; pane: 0; element?: never } & (T extends string ? { control: string } : { control?: never })
  : { state: S; pane: 0; control: string; element: number }

export type SemanticActionResult<A extends SemanticAction = SemanticAction> = {
  action: A
  control: string
  element: number
}

export type IdleOptions = WaitOptions & {
  quietForMs?: number
}

export type CaptureOptions = {
  settleMs?: number
  deadlineMs?: number
  allowIncomplete?: boolean
  includeAnsi?: boolean
  includeSvg?: boolean
}

export type StableCaptureOptions = Omit<CaptureOptions, "allowIncomplete">

export type WaitForExitResult =
  | { reason: "exited"; exit: ProcessExit }
  | { reason: "deadline" }

export type ArtifactManifest = {
  directory: string
  screenText: string
  screenFrame: string
  screenSvg: string
  metadata: string
  logsText: string
  transcript?: string
  recording?: string
}

type ProtocolKey =
  | "enter"
  | "escape"
  | "arrowUp"
  | "arrowDown"
  | "arrowLeft"
  | "arrowRight"
  | "tab"
  | "shiftTab"
  | "backspace"
  | "delete"
  | "home"
  | "end"
  | "pageUp"
  | "pageDown"

type InputAtom =
  | { type: "text"; value: string }
  | { type: "key"; value: ProtocolKey }
  | { type: "control"; value: ControlLetter }
  | { type: "bytes"; value: number[] }

type ProtocolHello = {
  type: "hello"
  protocolVersion: number
  termaVersion: string
}

type ProtocolResponse = {
  type: "response"
  id: number
  result: unknown
}

type ProtocolFailure = {
  type: "error"
  id: number | null
  error: {
    code: string
    message: string
    observed?: SemanticObservation
  }
}

type Pending = {
  resolve: (value: unknown) => void
  reject: (error: Error) => void
}

type DriverRequest = <T>(method: string, params?: unknown, sessionId?: string) => Promise<T>

export class TermaError extends Error {
  readonly code: string

  constructor(code: string, message: string, readonly observed?: SemanticObservation) {
    super(message)
    this.name = "TermaError"
    this.code = code
  }
}

export class IncompleteCaptureError extends Error {
  readonly capture: CaptureResult

  constructor(capture: CaptureResult) {
    super(`screen capture completed with ${capture.reason} instead of a settled frame`)
    this.name = "IncompleteCaptureError"
    this.capture = capture
  }
}

const nativePackages: Record<string, string> = {
  "darwin-arm64": "@terma/darwin-arm64",
  "darwin-x64": "@terma/darwin-x64",
  "linux-arm64": "@terma/linux-arm64-gnu",
  "linux-x64": "@terma/linux-x64-gnu",
}

export function resolveTermaBinary(explicit?: string): string {
  if (explicit) return explicit
  if (process.env.TERMA_BINARY) return process.env.TERMA_BINARY
  const target = `${process.platform}-${process.arch}`
  const packageName = nativePackages[target]
  if (!packageName) {
    throw new Error(`no packaged terma binary is available for ${target}; provide binaryPath`)
  }
  try {
    return createRequire(import.meta.url).resolve(`${packageName}/bin/terma`)
  } catch {
    throw new Error(`terma native package ${packageName} is not installed; provide binaryPath`)
  }
}

export class Terma implements AsyncDisposable {
  private readonly child: ChildProcessWithoutNullStreams
  private readonly pending = new Map<number, Pending>()
  private readonly ready: Promise<ProtocolHello>
  private nextRequestId = 1
  private nextSessionId = 1
  private closed = false
  private stderr = ""
  private readySettled = false
  private rejectReady: (error: Error) => void = () => {}
  private readonly artifacts: false | ArtifactOptions

  private constructor(options: DriverOptions) {
    const artifacts = options.artifacts
    if (artifacts && artifacts.semantic !== undefined && !["full", "redacted", "off"].includes(artifacts.semantic)) {
      throw new TypeError("artifacts.semantic must be full, redacted, or off")
    }
    this.artifacts = artifacts ? { ...artifacts } : false
    this.child = spawn(resolveTermaBinary(options.binaryPath), ["driver"], {
      cwd: options.cwd,
      env: { ...process.env, ...options.env },
      stdio: "pipe",
    })
    this.ready = new Promise<ProtocolHello>((resolve, reject) => {
      this.rejectReady = reject
      const lines = createInterface({ input: this.child.stdout })
      lines.on("line", (line) => {
        let message: ProtocolHello | ProtocolResponse | ProtocolFailure
        try {
          message = JSON.parse(line) as ProtocolHello | ProtocolResponse | ProtocolFailure
        } catch (error) {
          this.abort(new Error(`invalid terma driver response: ${String(error)}`))
          return
        }
        if (message.type === "hello") {
          if (this.readySettled) {
            this.abort(new Error("terma driver sent more than one hello message"))
            return
          }
          if (message.protocolVersion !== 1) {
            this.abort(new Error(`unsupported terma protocol version ${message.protocolVersion}`))
            return
          }
          this.readySettled = true
          resolve(message)
          return
        }
        if (message.type === "error") {
          if (message.id === null) {
            this.abort(new TermaError(message.error.code, message.error.message))
            return
          }
          const pending = this.pending.get(message.id)
          if (!pending) return
          this.pending.delete(message.id)
          pending.reject(new TermaError(message.error.code, message.error.message, message.error.observed))
          return
        }
        const pending = this.pending.get(message.id)
        if (!pending) return
        this.pending.delete(message.id)
        pending.resolve(message.result)
      })
      this.child.once("error", (error) => this.abort(error))
    })
    this.child.stderr.on("data", (chunk: Uint8Array) => {
      this.stderr = (this.stderr + new TextDecoder().decode(chunk)).slice(-8_192)
    })
    this.child.once("exit", (code, signal) => {
      if (this.closed) return
      const detail = this.stderr.trim()
      const error = new Error(
        `terma driver exited (${signal ?? code ?? "unknown"})${detail ? `: ${detail}` : ""}`,
      )
      this.abort(error)
    })
  }

  static async make(options: DriverOptions = {}): Promise<Terma> {
    const client = new Terma(options)
    await client.ready
    return client
  }

  async launch(options: LaunchOptions): Promise<Session> {
    const sessionId = `session-${this.nextSessionId++}`
    const temporaryRecording = options.record === true || options.record === "on-failure"
      ? join(tmpdir(), `terma-${process.pid}-${randomUUID()}.terma`)
      : undefined
    const record = temporaryRecording ?? options.record
    await this.request("launch", {
      command: [...options.command],
      cwd: options.cwd,
      record,
      recordPointer: options.recordPointer,
      cols: options.viewport?.cols,
      rows: options.viewport?.rows,
      cellWidth: options.viewport?.cellWidth,
      cellHeight: options.viewport?.cellHeight,
      host: options.host,
      color: options.color,
      maxBytes: options.maxBytes,
      env: options.env,
      inheritEnv: options.inheritEnv,
    }, sessionId)
    return new Session(
      (method, params, id) => this.request(method, params, id),
      sessionId,
      this.artifacts,
      temporaryRecording,
      options,
    )
  }

  async close(): Promise<void> {
    if (this.closed) return
    await this.request("shutdown")
    this.child.stdin.end()
    this.closed = true
  }

  async [Symbol.asyncDispose](): Promise<void> {
    await this.close()
  }

  private async request<T>(method: string, params?: unknown, sessionId?: string): Promise<T> {
    await this.ready
    if (this.closed) throw new Error("terma driver is closed")
    const id = this.nextRequestId++
    const result = new Promise<unknown>((resolve, reject) => {
      this.pending.set(id, { resolve, reject })
    })
    const request = JSON.stringify({ id, method, sessionId, ...(params === undefined ? {} : { params }) })
    this.child.stdin.write(`${request}\n`, (error) => {
      if (!error) return
      const pending = this.pending.get(id)
      this.pending.delete(id)
      pending?.reject(error)
      this.abort(error)
    })
    return result as Promise<T>
  }

  private failAll(error: Error): void {
    for (const pending of this.pending.values()) pending.reject(error)
    this.pending.clear()
  }

  private abort(error: Error): void {
    if (this.closed) return
    this.closed = true
    if (!this.readySettled) {
      this.readySettled = true
      this.rejectReady(error)
    }
    this.failAll(error)
    this.child.stdin.destroy()
    this.child.kill()
  }
}

export class Session implements AsyncDisposable {
  readonly screen: Screen
  readonly keyboard: Keyboard
  readonly mouse: Mouse
  readonly semantic: Semantic
  readonly logs: Logs
  readonly transcript: Transcript
  private stopped = false

  constructor(
    private readonly request: DriverRequest,
    readonly id: string,
    private readonly artifacts: false | ArtifactOptions = false,
    private readonly temporaryRecording?: string,
    private readonly launchOptions?: LaunchOptions,
  ) {
    this.screen = new Screen(request, id)
    this.keyboard = new Keyboard(request, id)
    this.mouse = new Mouse(request, id)
    this.semantic = new Semantic(request, id)
    this.logs = new Logs(request, id)
    this.transcript = new Transcript(request, id)
  }

  /** Bind an exact semantic control ID without reading the application. */
  locator(control: string): SemanticLocator {
    return new SemanticLocator(this, control)
  }

  /** Find an exact semantic role, optionally with an exact accessible name. */
  getByRole(role: string, options?: SemanticRoleOptions): SemanticLocator<SemanticSelector> {
    return new SemanticLocator(this, roleSelector(role, options))
  }

  /** Find an exact accessible name, regardless of role. */
  getByLabel(name: string): SemanticLocator<SemanticSelector> {
    semanticString(name, "name")
    return new SemanticLocator(this, { name })
  }

  status(): Promise<SessionStatus> {
    return this.request<WireSessionStatus>("status", undefined, this.id).then((status) => ({
      state: status.state,
      exit: status.exit,
      cols: status.cols,
      rows: status.rows,
      cellWidth: status.cell_width,
      cellHeight: status.cell_height,
      idleForMs: status.idle_for_ms,
      hasVisibleContent: status.has_visible_content,
      recording: status.recording,
      logsTruncated: status.logs_truncated,
    }))
  }

  waitForExit(options: WaitOptions = {}): Promise<WaitForExitResult> {
    return this.request("waitForExit", { timeoutMs: options.timeoutMs }, this.id)
  }

  resize(viewport: Viewport): Promise<void> {
    return this.request("resize", {
      cols: viewport.cols,
      rows: viewport.rows,
      cellWidth: viewport.cellWidth,
      cellHeight: viewport.cellHeight,
    }, this.id)
  }

  async recording(): Promise<Uint8Array> {
    const result = await this.request<{ bytes: number[] }>("recording", undefined, this.id)
    return Uint8Array.from(result.bytes)
  }

  async saveRecording(path: string): Promise<void> {
    await mkdir(dirname(path), { recursive: true })
    await writeFile(path, await this.recording())
  }

  shouldWriteFailureArtifacts(): boolean {
    return this.artifacts !== false && this.artifacts.onFailure !== false
  }

  /** Save a failed state or count assertion without repeating the semantic query. */
  async writeSemanticFailure(
    expected: SemanticState | number,
    result: TermaError | SemanticMatch<SemanticState, SemanticTarget> | SemanticCountMatch,
  ): Promise<string | undefined> {
    const options = this.artifacts
    if (!options || options.onFailure === false || options.semantic === "off") return
    const name = typeof expected === "number" ? "semantic-count" : "semantic-state"
    if (options.semantic === undefined || options.semantic === "full") {
      return (await this.writeArtifacts(name)).directory
    }

    // Do not capture then scrub: neither the terminal nor the launch settings
    // should be read. Never reuse a directory containing older raw captures.
    if (typeof expected === "number") semanticCount(expected)
    else if (!semanticStates.includes(expected)) throw new TypeError("invalid semantic state")
    const evidence = redactedEvidence(expected, result)
    await mkdir(options.directory, { recursive: true })
    const directory = await mkdtemp(join(options.directory, `${name}-`))
    await writeFile(join(directory, "semantic.json"), JSON.stringify(evidence, null, 2), { mode: 0o600 })
    return directory
  }

  async writeArtifacts(name = this.id): Promise<ArtifactManifest> {
    if (!this.artifacts) throw new Error("configure Terma artifacts before writing failure evidence")
    const directory = join(this.artifacts.directory, artifactName(name))
    const includeTranscript = this.artifacts.includeTranscript === true
    const capture = await this.screen.capture({
      allowIncomplete: true,
      includeAnsi: includeTranscript,
      includeSvg: true,
      deadlineMs: 250,
    })
    const [logs, status] = await Promise.all([this.logs.text(), this.status()])
    await mkdir(directory, { recursive: true })
    const manifest: ArtifactManifest = {
      directory,
      screenText: join(directory, "screen.txt"),
      screenFrame: join(directory, "screen.json"),
      screenSvg: join(directory, "screen.svg"),
      metadata: join(directory, "metadata.json"),
      logsText: join(directory, "logs.txt"),
    }
    await Promise.all([
      writeFile(manifest.screenText, capture.text),
      writeFile(manifest.screenFrame, JSON.stringify(capture.frame, null, 2)),
      writeFile(manifest.screenSvg, capture.svg ?? ""),
      writeFile(manifest.logsText, logs),
      writeFile(manifest.metadata, JSON.stringify({
        sessionId: this.id,
        captureReason: capture.reason,
        launch: artifactLaunchOptions(this.launchOptions),
        status,
      }, null, 2)),
    ])
    if (includeTranscript && capture.ansi) {
      manifest.transcript = join(directory, "transcript.ansi")
      await writeFile(manifest.transcript, capture.ansi)
    }
    if (this.artifacts.includeRecording && status.recording) {
      manifest.recording = join(directory, "recording.terma")
      await writeFile(manifest.recording, await this.recording())
    }
    return manifest
  }

  async withArtifactsOnFailure<T>(name: string, run: () => Promise<T>): Promise<T> {
    try {
      return await run()
    } catch (error) {
      if (this.shouldWriteFailureArtifacts()) await this.writeArtifacts(name)
      throw error
    }
  }

  async stop(): Promise<void> {
    if (this.stopped) return
    await this.request("stop", undefined, this.id)
    this.stopped = true
    if (this.temporaryRecording) await rm(this.temporaryRecording, { force: true })
  }

  async [Symbol.asyncDispose](): Promise<void> {
    await this.stop()
  }
}

export class Screen {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  waitForText(text: string | RegExp, options: WaitOptions = {}): Promise<void> {
    if (typeof text === "string") {
      return this.request("waitForText", { text, timeoutMs: options.timeoutMs }, this.sessionId)
    }
    return this.waitUntil((snapshot) => {
      text.lastIndex = 0
      return text.test(snapshot.text)
    }, options).then(() => undefined)
  }

  waitForIdle(options: IdleOptions = {}): Promise<void> {
    return this.request("waitForIdle", {
      quietForMs: options.quietForMs,
      timeoutMs: options.timeoutMs,
    }, this.sessionId)
  }

  async waitUntil(
    predicate: (snapshot: ScreenSnapshot) => boolean | Promise<boolean>,
    options: WaitOptions = {},
  ): Promise<ScreenSnapshot> {
    const timeoutMs = options.timeoutMs ?? 5_000
    const deadline = Date.now() + timeoutMs
    while (true) {
      const snapshot = await this.capture({ allowIncomplete: true, settleMs: 0, deadlineMs: 0 })
      if (await predicate(snapshot)) return snapshot
      if (Date.now() >= deadline) throw new Error("timed out waiting for visible terminal predicate")
      await new Promise((resolve) => setTimeout(resolve, 10))
    }
  }

  async capture(options: CaptureOptions = {}): Promise<ScreenSnapshot> {
    const wire = await this.request<WireCaptureResult>("capture", {
      settleMs: options.settleMs,
      deadlineMs: options.deadlineMs,
      includeAnsi: options.includeAnsi === true,
      includeSvg: options.includeSvg === true,
    }, this.sessionId)
    const capture: ScreenSnapshot = {
      reason: wire.reason,
      frame: wire.shot.frame,
      text: wire.shot.text,
      ...(options.includeAnsi ? { ansi: Uint8Array.from(wire.shot.ansi) } : {}),
      ...(wire.shot.svg ? { svg: wire.shot.svg } : {}),
    }
    if (!options.allowIncomplete && (capture.reason === "deadline" || capture.reason === "outputclosed")) {
      throw new IncompleteCaptureError(capture)
    }
    return capture
  }

  async frame(options: StableCaptureOptions = {}): Promise<Frame> {
    return (await this.capture(options)).frame
  }

  async text(options: StableCaptureOptions = {}): Promise<string> {
    return (await this.capture(options)).text
  }
}

export class Keyboard {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  type(value: string, options: { paceMs?: number } = {}): Promise<void> {
    return this.send([{ type: "text", value }], options.paceMs)
  }

  press(key: Key): Promise<void> {
    return this.send([keyAtom(key)])
  }

  sequence(keys: readonly Key[], options: { paceMs?: number } = {}): Promise<void> {
    return this.send(keys.map(keyAtom), options.paceMs)
  }

  write(value: Uint8Array): Promise<void> {
    return this.send([{ type: "bytes", value: Array.from(value) }])
  }

  private send(input: InputAtom[], paceMs = 0): Promise<void> {
    return this.request("send", { input, paceMs }, this.sessionId)
  }
}

export class Mouse {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  async click(x: number, y: number, options: { button?: "primary" | "secondary" } = {}): Promise<void> {
    safeInteger(x, "x")
    safeInteger(y, "y")
    await this.request("mouse", { type: "click", x, y, button: options.button }, this.sessionId)
  }

  async move(x: number, y: number): Promise<void> {
    safeInteger(x, "x")
    safeInteger(y, "y")
    await this.request("mouse", { type: "move", x, y }, this.sessionId)
  }

  async drag(
    fromX: number,
    fromY: number,
    toX: number,
    toY: number,
    options: { steps?: number; paceMs?: number } = {},
  ): Promise<void> {
    safeInteger(fromX, "fromX")
    safeInteger(fromY, "fromY")
    safeInteger(toX, "toX")
    safeInteger(toY, "toY")
    if (options.steps !== undefined) safeInteger(options.steps, "steps")
    if (options.paceMs !== undefined) safeInteger(options.paceMs, "paceMs")
    await this.request("mouse", {
      type: "drag",
      fromX,
      fromY,
      toX,
      toY,
      steps: options.steps,
      paceMs: options.paceMs,
    }, this.sessionId)
  }
}

function safeInteger(value: number, name: string): void {
  // JSON replaces non-finite numbers with null and cannot preserve unsafe integers.
  if (!Number.isSafeInteger(value)) throw new RangeError(`${name} must be a safe integer`)
}

function semanticString(value: unknown, field: string): asserts value is string {
  const bytes = typeof value === "string" ? Buffer.byteLength(value, "utf8") : 0
  if (bytes < 1 || bytes > 256) {
    throw new TypeError(`semantic ${field} must contain 1..256 UTF-8 bytes`)
  }
}

function semanticIndex(value: unknown): asserts value is number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 0xffff_ffff) {
    throw new RangeError("semantic index must be an integer in 0..4294967295")
  }
}

function semanticIdentity(
  value: unknown, kind: "selector" | "scope" | "relative",
  budget: { steps: number }, filterDepth: number,
): SemanticRelative {
  if (++budget.steps > 32) {
    throw new TypeError("semantic selector must contain at most 32 selector steps")
  }
  if (filterDepth > 8) {
    throw new TypeError("semantic selector must contain at most 8 nested has/hasNot filters")
  }
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new TypeError("semantic selector must be an object")
  }
  const identity = value as Record<string, unknown>
  const keys = Object.keys(identity)
  if ("control" in identity) {
    if (kind === "selector" || keys.some((key) => key !== "control")) {
      throw new TypeError("semantic control scope or relative cannot include modifiers")
    }
    semanticString(identity.control, "control")
    return Object.freeze({ control: identity.control })
  }
  for (const key of keys) {
    if (
      key !== "role" && key !== "name" && key !== "index" && key !== "last"
      && key !== "has" && key !== "hasNot" && (key !== "within" || kind === "scope")
    ) {
      throw new TypeError("semantic selector or scope has an unknown field")
    }
  }
  if (identity.role === undefined && identity.name === undefined) {
    throw new TypeError("semantic selector requires a role or name")
  }
  if (identity.role !== undefined) semanticString(identity.role, "role")
  if (identity.name !== undefined) semanticString(identity.name, "name")
  if (identity.index !== undefined) semanticIndex(identity.index)
  if (identity.last !== undefined && typeof identity.last !== "boolean") {
    throw new TypeError("semantic last must be a boolean")
  }
  if (identity.index !== undefined && identity.last === true) {
    throw new TypeError("semantic index and last cannot be combined")
  }
  const selector: Record<string, unknown> = {
    ...(identity.role === undefined ? {} : { role: identity.role }),
    ...(identity.name === undefined ? {} : { name: identity.name }),
    ...(identity.index === undefined ? {} : { index: identity.index }),
    ...(identity.last === undefined ? {} : { last: identity.last }),
  }
  for (const key of ["has", "hasNot"] as const) {
    if (identity[key] !== undefined) {
      selector[key] = semanticIdentity(identity[key], "relative", budget, filterDepth + 1)
    }
  }
  if (identity.within !== undefined) {
    if (!Array.isArray(identity.within) || identity.within.length > 8) {
      throw new TypeError("semantic selector within must contain at most 8 scopes")
    }
    selector.within = Object.freeze(Array.from(identity.within, (scope) =>
      semanticIdentity(scope, "scope", budget, filterDepth)))
  }
  return Object.freeze(selector) as SemanticSelector
}

function validateSelector(selector: SemanticSelector): SemanticSelector {
  return semanticIdentity(selector, "selector", { steps: 0 }, 0) as SemanticSelector
}

function roleSelector(role: string, options: SemanticRoleOptions = {}): SemanticSelector {
  // Validate the required role before adding a name, so invalid calls cannot broaden discovery.
  semanticString(role, "role")
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw new TypeError("semantic role options must be an object")
  }
  if (Object.keys(options).some((key) => key !== "name")) {
    throw new TypeError("semantic role options have an unknown field")
  }
  return validateSelector({ role, name: options.name })
}

function semanticDeadline(value: unknown, name: string): void {
  if (value !== undefined && (typeof value !== "number" || !Number.isInteger(value) || value < 1 || value > 30_000)) {
    throw new RangeError(`${name} must be an integer in 1..30000`)
  }
}

function semanticCount(value: unknown): asserts value is number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 0xffff_ffff) {
    throw new RangeError("count must be an integer in 0..4294967295")
  }
}

function semanticTarget(target: SemanticTarget, { element, deadlineMs }: SemanticOptions) {
  if (element !== undefined) safeInteger(element, "element")
  semanticDeadline(deadlineMs, "deadlineMs")
  if (typeof target === "string") semanticString(target, "control")
  return {
    ...(typeof target === "string" ? { control: target } : { selector: validateSelector(target) }),
    element, deadlineMs,
  }
}

/** Fresh semantic operations on applications launched with host: "opentui". */
export class Semantic {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  private query(target: SemanticTarget, countOnly: boolean, { deadlineMs }: SemanticReadOptions) {
    return this.request<SemanticQueryResult>("querySemantic", {
      ...semanticTarget(target, { deadlineMs }), countOnly,
    }, this.sessionId)
  }

  /** Count one fresh snapshot, without actions, watches, or polling. */
  async count(target: SemanticTarget, options: SemanticReadOptions = {}): Promise<number> {
    return (await this.query(target, true, options)).count
  }

  /** Read snapshot members in provider nodes-array order. The default deadline is 1000 ms. */
  async all(target: SemanticTarget, options: SemanticReadOptions = {}): Promise<SemanticItem[]> {
    return (await this.query(target, false, options)).items!
  }

  /** Check one fresh snapshot's exact count. The default deadline is 1000 ms. */
  async assertCount(
    target: SemanticTarget, count: number, { deadlineMs }: SemanticReadOptions = {},
  ): Promise<SemanticCountMatch> {
    semanticCount(count)
    semanticDeadline(deadlineMs, "deadlineMs")
    return this.request("assertSemanticCount", {
      ...semanticTarget(target, {}), count, deadlineMs,
    }, this.sessionId)
  }

  /** Wait for an exact count through provider events. The default timeout is 5000 ms. */
  async waitForCount(
    target: SemanticTarget, count: number, { timeoutMs }: WaitOptions = {},
  ): Promise<SemanticCountMatch> {
    semanticCount(count)
    semanticDeadline(timeoutMs, "timeoutMs")
    return this.request("waitSemanticCount", {
      ...semanticTarget(target, {}), count, timeoutMs,
    }, this.sessionId)
  }

  async focus(target: SemanticTarget, options: SemanticOptions = {}): Promise<SemanticActionResult<"focus">> {
    return this.request("semanticAction", { ...semanticTarget(target, options), action: "focus" }, this.sessionId)
  }

  async activate(target: SemanticTarget, options: SemanticOptions = {}): Promise<SemanticActionResult<"activate">> {
    return this.request("semanticAction", { ...semanticTarget(target, options), action: "activate" }, this.sessionId)
  }

  /** Check one fresh snapshot. Only an observed mismatch rejects with SEMANTIC_MISMATCH. */
  async assert<S extends SemanticState, T extends SemanticTarget = string>(
    target: T, state: S, options: SemanticOptions = {},
  ): Promise<SemanticMatch<S, T>> {
    return this.request("assertSemantic", { ...semanticTarget(target, options), state }, this.sessionId)
  }

  /** Wait for provider changes without blocking input or actions on the same session. */
  async waitFor<S extends SemanticState, T extends SemanticTarget = string>(
    target: T, state: S, { element, timeoutMs }: SemanticWaitOptions = {},
  ): Promise<SemanticMatch<S, T>> {
    semanticDeadline(timeoutMs, "timeoutMs")
    return this.request("waitSemantic", { ...semanticTarget(target, { element }), state, timeoutMs }, this.sessionId)
  }
}

/** A reusable ID or selector. Each operation resolves a fresh provider snapshot. */
export class SemanticLocator<T extends SemanticTarget = string> {
  // Keep session configuration and its environment out of matcher diagnostics.
  readonly #session: Session
  readonly target: T

  constructor(session: Session, target: T) {
    this.#session = session
    if (typeof target === "string") semanticString(target, "control")
    this.target = (typeof target === "string" ? target : validateSelector(target)) as T
  }

  get session(): Session {
    return this.#session
  }

  get control(): T extends string ? string : undefined {
    return (typeof this.target === "string" ? this.target : undefined) as T extends string ? string : undefined
  }

  getByRole(role: string, options?: SemanticRoleOptions): SemanticLocator<SemanticSelector> {
    return this.descendant(roleSelector(role, options))
  }

  getByLabel(name: string): SemanticLocator<SemanticSelector> {
    semanticString(name, "name")
    return this.descendant({ name })
  }

  /** Select a zero-based snapshot position lazily. Each operation resolves it again. */
  nth(index: number): SemanticLocator<SemanticSelector> {
    semanticIndex(index)
    const { last: _, ...target } = this.unpositioned("nth")
    return new SemanticLocator(this.#session, { ...target, index })
  }

  first(): SemanticLocator<SemanticSelector> {
    return this.nth(0)
  }

  /** Select the last snapshot member lazily. */
  last(): SemanticLocator<SemanticSelector> {
    const { index: _, ...target } = this.unpositioned("last")
    return new SemanticLocator(this.#session, { ...target, last: true })
  }

  /** Add exact-name and candidate-relative descendant constraints before positioning. */
  filter(options: SemanticFilterOptions): SemanticLocator<SemanticSelector> {
    const target = this.unpositioned("filter")
    if (options === null || typeof options !== "object" || Array.isArray(options)) {
      throw new TypeError("semantic filter options must be an object")
    }
    if (Object.keys(options).some((key) => key !== "name" && key !== "has" && key !== "hasNot")) {
      throw new TypeError("semantic filter options have an unknown field")
    }
    if (options.name === undefined && options.has === undefined && options.hasNot === undefined) {
      throw new TypeError("semantic filter requires name, has, or hasNot")
    }
    if (options.name !== undefined) {
      semanticString(options.name, "name")
      if (target.name !== undefined && target.name !== options.name) {
        throw new TypeError("semantic filter cannot replace an existing name")
      }
    }
    const predicates: { has?: SemanticRelative; hasNot?: SemanticRelative } = {}
    for (const key of ["has", "hasNot"] as const) {
      const relative = options[key]
      if (relative === undefined) continue
      if (!(relative instanceof SemanticLocator)) {
        throw new TypeError("semantic descendant filter must be a SemanticLocator")
      }
      if (relative.#session !== this.#session) {
        throw new TypeError("semantic descendant filter must belong to the same session")
      }
      if (target[key] !== undefined) {
        throw new TypeError("semantic filter cannot replace an existing descendant constraint")
      }
      predicates[key] = typeof relative.target === "string"
        ? { control: relative.target }
        : relative.target
    }
    return new SemanticLocator(this.#session, {
      ...target, ...(options.name === undefined ? {} : { name: options.name }), ...predicates,
    })
  }

  private unpositioned(operation: string): SemanticSelector {
    const target: SemanticTarget = this.target
    if (typeof target === "string" || target.index !== undefined || target.last === true) {
      throw new TypeError(`${operation} requires an unpositioned semantic selector`)
    }
    return target
  }

  count(options?: SemanticReadOptions): Promise<number> {
    return this.#session.semantic.count(this.target, options)
  }

  assertCount(count: number, options?: SemanticReadOptions): Promise<SemanticCountMatch> {
    return this.#session.semantic.assertCount(this.target, count, options)
  }

  waitForCount(count: number, options?: WaitOptions): Promise<SemanticCountMatch> {
    return this.#session.semantic.waitForCount(this.target, count, options)
  }

  /**
   * Capture membership as live exact-ID locators, not positions.
   * No element guard is implied. Pass element from semantic.all or waitFor explicitly.
   */
  async all(options?: SemanticReadOptions): Promise<SemanticLocator<string>[]> {
    const items = await this.#session.semantic.all(this.target, options)
    return items.map(({ control }) => this.#session.locator(control))
  }

  private descendant(selector: SemanticSelector): SemanticLocator<SemanticSelector> {
    const target: SemanticTarget = this.target
    let within: SemanticScope[]
    if (typeof target === "string") {
      within = [{ control: target }]
    } else {
      const { within: scopes, ...scope } = target
      within = [...(scopes ?? []), scope]
    }
    return new SemanticLocator(this.#session, { ...selector, within })
  }

  focus(options?: SemanticOptions): Promise<SemanticActionResult<"focus">> {
    return this.#session.semantic.focus(this.target, options)
  }

  /** Invoke the opted-in activation handler once, without mouse input or automatic waits. */
  click(options?: SemanticOptions): Promise<SemanticActionResult<"activate">> {
    return this.#session.semantic.activate(this.target, options)
  }

  assert<S extends SemanticState>(state: S, options?: SemanticOptions): Promise<SemanticMatch<S, T>> {
    return this.#session.semantic.assert(this.target, state, options)
  }

  waitFor<S extends SemanticState>(state: S, options?: SemanticWaitOptions): Promise<SemanticMatch<S, T>> {
    return this.#session.semantic.waitFor(this.target, state, options)
  }
}

export class Logs {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  async text(): Promise<string> {
    const result = await this.request<{ bytes: number[] }>("logs", { ansi: false }, this.sessionId)
    return new TextDecoder().decode(Uint8Array.from(result.bytes))
  }
}

export class Transcript {
  constructor(private readonly request: DriverRequest, private readonly sessionId: string) {}

  async ansi(): Promise<Uint8Array> {
    const result = await this.request<{ bytes: number[] }>("logs", { ansi: true }, this.sessionId)
    return Uint8Array.from(result.bytes)
  }
}

const namedKeys = {
  Enter: "enter",
  Escape: "escape",
  ArrowUp: "arrowUp",
  ArrowDown: "arrowDown",
  ArrowLeft: "arrowLeft",
  ArrowRight: "arrowRight",
  Tab: "tab",
  "Shift+Tab": "shiftTab",
  Backspace: "backspace",
  Delete: "delete",
  Home: "home",
  End: "end",
  PageUp: "pageUp",
  PageDown: "pageDown",
} as const satisfies Record<Exclude<Key, `Control+${string}`>, ProtocolKey>

function keyAtom(key: Key): InputAtom {
  if (isControlKey(key)) {
    return { type: "control", value: key.slice("Control+".length).toLowerCase() as ControlLetter }
  }
  return { type: "key", value: namedKeys[key] }
}

function isControlKey(key: Key): key is `Control+${Uppercase<ControlLetter>}` {
  return key.startsWith("Control+")
}

// Project only known scalar fields. Never serialize a receipt, a driver
// message or an unknown extension, even when a custom binary supplies it.
function redactedEvidence(
  expected: SemanticState | number,
  result: TermaError | SemanticMatch<SemanticState, SemanticTarget> | SemanticCountMatch,
) {
  if (!(result instanceof TermaError)) {
    const observed = "count" in result
      ? { kind: "count", count: Number.isSafeInteger(result.count) ? result.count : undefined }
      : { kind: "matched", element: Number.isSafeInteger(result.element) ? result.element : undefined }
    return { expected, negated: true, observed }
  }
  const base = { expected, negated: false }
  const observed = result.observed
  if (observed?.kind === "count" && Number.isSafeInteger(observed.count)) {
    return { ...base, observed: { kind: "count", count: observed.count } }
  }
  if (observed?.kind === "absent") return { ...base, observed: { kind: "absent" } }
  if (observed?.kind === "present" && Number.isSafeInteger(observed.element)
    && typeof observed.disabled === "boolean" && typeof observed.focused === "boolean") {
    return { ...base, observed: {
      kind: "present", element: observed.element, disabled: observed.disabled, focused: observed.focused,
    } }
  }
  // Older drivers report only a free-form message. Omit it rather than parsing it.
  return base
}

function artifactName(name: string): string {
  const safe = name.replace(/[^A-Za-z0-9_.-]+/g, "-").replace(/^-+|-+$/g, "")
  return safe || "failure"
}

function artifactLaunchOptions(options?: LaunchOptions): LaunchOptions | undefined {
  if (!options?.env) return options
  return {
    ...options,
    env: Object.fromEntries(Object.keys(options.env).map((key) => [key, "[redacted]"])),
  }
}
