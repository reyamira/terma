import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

import {
  IncompleteCaptureError, namedSessionRequest, resolveTermaBinary, Semantic,
  SemanticLocator, Terma, TermaError,
  type JsonValue, type NamedSessionPayload, type NamedSessionRequest,
} from "./index"
import { termaMatchers } from "./vitest"
import type { DriverResult } from "./driver.generated"
import type { Session } from "./index"

type DriverRequest = ConstructorParameters<typeof Semantic>[0]

const binaryPath = process.env.TERMA_TEST_BINARY ?? resolve(import.meta.dir, "../../../target/debug/terma")
let terminal: Terma

beforeAll(async () => {
  terminal = await Terma.make({ binaryPath })
})

afterAll(async () => {
  await terminal.close()
})

describe("named MCP tool bindings", () => {
  test("keeps MCP arguments and full-width integers unchanged", () => {
    const arguments_ = {
      name: "demo",
      input: [{ type: "text" as const, text: "hello" }],
      paceMs: 9_007_199_254_740_993n,
    }
    const request = namedSessionRequest("send_input", arguments_)
    const name: "send_input" = request.name
    const wire: JsonValue = request

    expect(name).toBe("send_input")
    expect(request.arguments).toBe(arguments_)
    expect(wire).toEqual({ name: "send_input", arguments: arguments_ })
    expect(request.arguments.paceMs).toBe(9_007_199_254_740_993n)
  })

  test("types tool arguments, exclusive semantic queries, and success payloads", () => {
    const screen = namedSessionRequest("get_screen", { name: "demo", pane: 0 })
    const query = namedSessionRequest("query_semantic", {
      name: "demo",
      selector: {
        role: "button",
        has: { control: "icon" },
        within: [{ control: "toolbar" }],
      },
      countOnly: true,
    })
    const receipt: NamedSessionPayload<"send_input"> = "sent input to demo"
    const payload: NamedSessionPayload<"get_screen"> = {
      name: "demo", text: "ready", state: "running", cols: 80, rows: 24,
    }
    const completion: NamedSessionPayload<"export_video"> = { path: "demo.mp4" }
    const requests: NamedSessionRequest[] = [screen, query]
    const queryById = namedSessionRequest("query_semantic", { name: "demo", control: "submit" })

    // Compile these refusals without sending invalid requests or using a transport.
    const rejected = () => {
      // @ts-expect-error The embedded driver's launch method is not a named MCP tool.
      namedSessionRequest("launch", { command: ["sh"] })
      // @ts-expect-error Named MCP tools require their named-session arguments.
      namedSessionRequest("get_screen", {})
      // @ts-expect-error MCP text input uses text, not the embedded driver's value.
      namedSessionRequest("send_input", { name: "demo", input: [{ type: "text", value: "hello" }] })
      // @ts-expect-error An exact ID and selector cannot appear in the same semantic query.
      namedSessionRequest("query_semantic", { name: "demo", control: "submit", selector: { role: "button" } })
      // @ts-expect-error A semantic query must supply an exact ID or selector.
      namedSessionRequest("query_semantic", { name: "demo" })
      // @ts-expect-error A text receipt is not a structured MCP content block.
      const content: NamedSessionPayload<"send_input"> = { type: "text", text: receipt }
      // @ts-expect-error A screen payload is structured, not a text receipt.
      const text: NamedSessionPayload<"get_screen"> = "ready"
      // @ts-expect-error The request discriminator must agree with its arguments.
      const mismatch: NamedSessionRequest = { name: "send_input", arguments: { name: "demo", text: "ready" } }
      // @ts-expect-error A transport task envelope is not the video completion payload.
      const task: NamedSessionPayload<"export_video"> = { task: { taskId: "task-1" } }
      void [content, text, mismatch, task]
    }
    void rejected

    expect(requests.map((request) => request.name)).toEqual(["get_screen", "query_semantic"])
    expect(queryById.arguments.control).toBe("submit")
    expect(receipt).toBe("sent input to demo")
    expect(payload.text).toBe("ready")
    expect(completion.path).toBe("demo.mp4")
  })
})

describe("embedded driver bindings", () => {
  test("keeps methods, parameters, session IDs, and results correlated", () => {
    // Type-check the transport boundary without sending invalid protocol messages.
    const contracts = async (request: DriverRequest, semantic: Semantic, session: Session) => {
      const status = await request("status", undefined, "session-1")
      const width: number = status.cell_width
      const capture = await request("capture", { includeSvg: true }, "session-1")
      const version: 1 = capture.shot.frame.version
      const receipt: null = await request("resize", { cols: 80, rows: 24 }, "session-1")
      const shutdown: null = await request("shutdown")
      const match = await semantic.assert("submit", "focused")
      const state: "focused" = match.state
      const pane: 0 = match.pane
      const element: number = match.element
      const action: "focus" = (await semantic.focus("submit")).action
      const absent = await semantic.assert({ role: "button" }, "absent")
      const noElement: undefined = absent.element
      const noControl: undefined = absent.control

      // @ts-expect-error Every session operation requires its envelope session ID.
      request("status", undefined)
      // @ts-expect-error A parameter field cannot replace the envelope session ID.
      request("resize", { cols: 80, rows: 24, sessionId: "session-1" })
      // @ts-expect-error Shutdown has no session target.
      request("shutdown", undefined, "session-1")
      // @ts-expect-error Unit methods do not accept parameter objects.
      request("status", {}, "session-1")
      // @ts-expect-error Driver methods do not use named MCP tool identifiers.
      request("get_screen", { name: "session-1" }, "session-1")
      // @ts-expect-error Resize requires dimensions, not waitForText parameters.
      request("resize", { text: "ready" }, "session-1")
      // @ts-expect-error Driver text input uses value, not the named MCP text field.
      request("send", { input: [{ type: "text", text: "hello" }] }, "session-1")
      // @ts-expect-error JSON Lines driver integers use numbers, not bigint.
      request("send", { input: [], paceMs: 1n }, "session-1")
      // @ts-expect-error An exact control and selector cannot identify the same query.
      request("querySemantic", { control: "submit", selector: { role: "button" } }, "session-1")
      const ambiguousMethod: "resize" | "waitForText" = status.recording ? "resize" : "waitForText"
      // @ts-expect-error Parameters must match every possible method, not only one union member.
      request(ambiguousMethod, { text: "ready" }, "session-1")
      // @ts-expect-error Status results do not have capture payloads.
      const wrongResult: DriverResult<"capture"> = await request("status", undefined, "session-1")
      // @ts-expect-error Status uses snake_case fields on the wire.
      const camelCase: number = status.cellWidth
      // @ts-expect-error A focused result cannot claim another semantic state.
      const wrongState: "absent" = match.state
      // @ts-expect-error A focus receipt cannot claim activation.
      const wrongAction: "activate" = (await semantic.focus("submit")).action
      // @ts-expect-error Public void methods do not expose wire null receipts.
      const wireNull: null = await session.resize({ cols: 80, rows: 24 })
      void [width, version, receipt, shutdown, state, pane, element, action, noElement, noControl]
      void [wrongResult, camelCase, wrongState, wrongAction, wireNull]
    }
    void contracts
  })
})

describe("isolated terminal sessions", () => {
  test("types only implemented key descriptions", () => {
    type ImplementedKey = Parameters<import("./index").Keyboard["press"]>[0]
    const valid: ImplementedKey[] = ["Enter", "ArrowDown", "Control+C"]
    // @ts-expect-error unsupported chords must not compile as terminal input.
    const invalid: ImplementedKey = "Meta+X"

    expect(valid).toHaveLength(3)
    void invalid
  })

  test("prefers an explicitly configured native binary", () => {
    expect(resolveTermaBinary(binaryPath)).toBe(binaryPath)
  })

  test("drives a visible screen through typed keyboard operations", async () => {
    await using session = await terminal.launch({
      command: [
        "sh",
        "-c",
        "printf ready; IFS= read -r line; printf '\\r\\ngot:%s' \"$line\"; IFS= read -r line",
      ],
      viewport: { cols: 20, rows: 4 },
    })

    expect(await session.screen.waitForText("ready", { timeoutMs: 2_000 })).toBeUndefined()
    expect(await session.keyboard.type("hello")).toBeUndefined()
    expect(await session.keyboard.press("Enter")).toBeUndefined()
    expect(await session.screen.waitForText("got:hello", { timeoutMs: 2_000 })).toBeUndefined()
    expect(await session.resize({ cols: 30, rows: 5 })).toBeUndefined()

    const capture = await session.screen.capture({ settleMs: 10, deadlineMs: 2_000 })
    expect(capture.frame.cols).toBe(30)
    expect(capture.text).toMatchInlineSnapshot(`
      "readyhello

      got:hello"
    `)
    expect((await session.transcript.ansi()).byteLength).toBeGreaterThan(0)
  })

  test("sends exact mouse gestures and keeps the session usable after errors", async () => {
    const reports = [
      "\x1b[<0;3;4M", "\x1b[<0;3;4m",
      "\x1b[<2;5;2M", "\x1b[<2;5;2m",
      "\x1b[<35;6;3M",
      "\x1b[<0;1;1M", "\x1b[<32;3;2M", "\x1b[<32;5;3M", "\x1b[<0;5;3m",
    ].join("")
    await using session = await terminal.launch({
      command: [
        "sh",
        "-c",
        `stty raw -echo opost onlcr; printf '\\033[?1003h\\033[?1006hREADY\\r\\n'; od -An -tx1 -v -N ${reports.length}`,
      ],
      viewport: { cols: 80, rows: 12 },
      record: true,
      recordPointer: true,
    })
    await session.screen.waitForText("READY", { timeoutMs: 2_000 })

    await expect(session.mouse.drag(0, 0, 4, 2, { steps: 0 })).rejects.toMatchObject({ name: "TermaError" })
    await expect(session.mouse.click(80, 0)).rejects.toMatchObject({ name: "TermaError" })
    await expect(session.mouse.move(Number.NaN, 0)).rejects.toBeInstanceOf(RangeError)
    await expect(session.mouse.drag(0, 0, 4, 2, { steps: Number.POSITIVE_INFINITY })).rejects.toBeInstanceOf(RangeError)
    await expect(session.mouse.drag(0, 0, 4, 2, { paceMs: Number.NaN })).rejects.toBeInstanceOf(RangeError)
    await expect(session.mouse.drag(0, 0, 4, 2, { steps: 1.5 })).rejects.toBeInstanceOf(RangeError)

    await session.mouse.click(2, 3)
    await session.mouse.click(4, 1, { button: "secondary" })
    await session.mouse.move(5, 2)
    await session.mouse.drag(0, 0, 4, 2, { steps: 2, paceMs: 0 })
    expect(await session.waitForExit({ timeoutMs: 2_000 })).toMatchObject({
      reason: "exited",
      exit: { code: 0 },
    })

    const hex = (await session.logs.text()).split("READY")[1]!.trim().split(/\s+/)
    expect(Buffer.from(hex.map((byte) => Number.parseInt(byte, 16))).toString()).toBe(reports)
    const recording = new TextDecoder().decode(await session.recording())
    const entries = recording.trim().split("\n").map((line) => JSON.parse(line))
    expect(entries[0]).toMatchObject({ type: "header", version: 2 })
    expect(entries.filter((entry) => entry.type === "pointer").map(({ x, y, phase, button }) => ({
      x, y, phase, button: button ?? "primary",
    }))).toEqual([
      { x: 2, y: 3, phase: "press", button: "primary" },
      { x: 2, y: 3, phase: "release", button: "primary" },
      { x: 4, y: 1, phase: "press", button: "secondary" },
      { x: 4, y: 1, phase: "release", button: "secondary" },
      { x: 5, y: 2, phase: "move", button: "primary" },
      { x: 0, y: 0, phase: "press", button: "primary" },
      { x: 2, y: 1, phase: "move", button: "primary" },
      { x: 4, y: 2, phase: "move", button: "primary" },
      { x: 4, y: 2, phase: "release", button: "primary" },
    ])
  })

  test("exposes current screen separately from logs", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "printf 'one\\r\\ntwo\\r\\nthree\\r\\nfour\\r\\nfive\\r\\n'; IFS= read -r line"],
      viewport: { cols: 20, rows: 2 },
    })

    await session.screen.waitForText("five", { timeoutMs: 2_000 })

    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).not.toContain("one")
    expect(await session.logs.text()).toContain("one")
  })

  test("refuses to treat a deadline capture as stable by default", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "IFS= read -r line"],
    })
    // With no output, each capture measures settling from its own start.

    await expect(
      session.screen.capture({ settleMs: 1_000, deadlineMs: 50 }),
    ).rejects.toBeInstanceOf(IncompleteCaptureError)

    const capture = await session.screen.capture({
      settleMs: 1_000,
      deadlineMs: 50,
      allowIncomplete: true,
    })
    expect(capture.reason).toBe("deadline")
  })

  test("reports a completed command status and exit code", async () => {
    await using session = await terminal.launch({ command: ["sh", "-c", "printf finished; exit 7"] })
    const result = await session.waitForExit({ timeoutMs: 2_000 })
    const status = await session.status()

    expect(result).toMatchObject({ reason: "exited", exit: { code: 7 } })
    expect(status.state).toBe("exited")
    expect(status.exit?.code).toBe(7)
    const capture = await session.screen.capture({ settleMs: 10, deadlineMs: 2_000 })
    expect(capture.reason).toBe("exited")
    expect(capture.text).toBe("finished")
  })

  test("accepts implemented control chords as typed key strings", async () => {
    await using session = await terminal.launch({
      command: [
        "sh",
        "-c",
        "stty -echo -icanon -isig; printf ready; byte=$(dd bs=1 count=1 2>/dev/null | od -An -tu1); printf ' key:%s' \"$byte\"; IFS= read -r line",
      ],
    })

    await session.screen.waitForText("ready", { timeoutMs: 2_000 })
    await session.keyboard.press("Control+C")
    await session.screen.waitForText("key:", { timeoutMs: 2_000 })
    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).toContain("3")
  })

  test("supports isolated application environments", async () => {
    await using isolated = await Terma.make({
      binaryPath,
      env: { TERMA_PARENT_ONLY: "leak" },
    })
    await using session = await isolated.launch({
      command: ["/bin/sh", "-c", "printf '%s:%s' \"${TERMA_PARENT_ONLY-unset}\" \"$VISIBLE\"; IFS= read -r line"],
      inheritEnv: false,
      env: { VISIBLE: "set" },
    })

    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).toBe("unset:set")
  })

  test("waits for stateful regular expressions and async client predicates", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "stty -echo; printf ready; IFS= read -r line; printf '\\r\\nsaved 12 files'; IFS= read -r line"],
    })
    await session.screen.waitForText("ready", { timeoutMs: 2_000 })
    const checked = Promise.withResolvers<void>()
    const pending = session.screen.waitUntil(async (screen) => {
      if (screen.text === "ready") {
        checked.resolve()
        return false
      }
      return screen.text.endsWith("files")
    }, { timeoutMs: 2_000 })
    await checked.promise
    await session.keyboard.press("Enter")
    const snapshot = await pending
    expect(snapshot.text).toBe("ready\nsaved 12 files")
    const pattern = /^ready\nsaved \d+ files$/g
    pattern.lastIndex = 1
    await session.screen.waitForText(pattern, { timeoutMs: 0 })
  })

  test("records resized sessions and saves their timelines", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-recording-test-"))
    try {
      const path = join(directory, "resize.terma")
      await using session = await terminal.launch({
        command: ["sh", "-c", "printf ready; IFS= read -r line"],
        record: true,
      })
      await session.screen.waitForText("ready", { timeoutMs: 2_000 })
      await session.resize({ cols: 100, rows: 32 })
      await session.saveRecording(path)

      const recording = await readFile(path, "utf8")
      expect(recording).toContain('"type":"resize"')
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })

  test("writes explicit failure artifacts with snapshot and recording evidence", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-artifacts-test-"))
    try {
      await using reporting = await Terma.make({
        binaryPath,
        artifacts: { directory, includeTranscript: true, includeRecording: true },
      })
      await using session = await reporting.launch({
        command: ["sh", "-c", "printf evidence; IFS= read -r line"],
        record: "on-failure",
        env: { API_TOKEN: "sensitive" },
      })
      await session.screen.waitForText("evidence", { timeoutMs: 2_000 })

      const result = await termaMatchers.toHaveScreenText(session, "different")
      expect(result.pass).toBe(false)
      expect(await readFile(join(directory, "screen-text", "screen.txt"), "utf8")).toBe("evidence")
      expect((await readFile(join(directory, "screen-text", "screen.svg"), "utf8")).startsWith("<svg")).toBe(true)
      expect(await readFile(join(directory, "screen-text", "transcript.ansi"), "utf8")).toContain("evidence")
      expect(await readFile(join(directory, "screen-text", "recording.terma"), "utf8")).toContain("output")
      const metadata = await readFile(join(directory, "screen-text", "metadata.json"), "utf8")
      expect(metadata).toContain('"API_TOKEN": "[redacted]"')
      expect(metadata).not.toContain("sensitive")
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })

  test("drives an alternate-screen terminal workflow and snapshots its selected view", async () => {
    await using session = await terminal.launch({
      command: [
        "sh",
        "-c",
        "stty -echo -icanon; printf '\\033[?1049h\\033[2J\\033[HMenu\\r\\n> First\\r\\n  Second'; dd bs=1 count=3 >/dev/null 2>&1; printf '\\033[2J\\033[HMenu\\r\\n  First\\r\\n> Second'; dd bs=1 count=1 >/dev/null 2>&1; printf '\\033[2J\\033[HSelected: Second'; IFS= read -r line",
      ],
      viewport: { cols: 24, rows: 5 },
    })

    await session.screen.waitForText("First", { timeoutMs: 2_000 })
    await session.keyboard.sequence(["ArrowDown", "Enter"])
    await session.screen.waitForText("Selected: Second", { timeoutMs: 2_000 })

    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).toMatchInlineSnapshot(`"Selected: Second"`)
  })
})

const semanticApplication = `
  import { BoxRenderable } from "@opentui/core"
  import { createTestRenderer } from "@opentui/core/testing"
  import { provideTerma } from "./src/index.ts"

  const { renderer, renderOnce } = await createTestRenderer({ width: 40, height: 20 })
  const makeSubmit = () => new BoxRenderable(renderer, {
    id: "submit", width: 10, height: 1, focusable: true,
  })
  let submit = makeSubmit()
  const profile = new BoxRenderable(renderer, { id: "profile", width: 20, height: 3 })
  const toolbar = new BoxRenderable(renderer, { id: "toolbar", width: 20, height: 2 })
  toolbar.add(submit)
  profile.add(toolbar)
  const archive = new BoxRenderable(renderer, { id: "archive", width: 20, height: 3 })
  const archivedSave = new BoxRenderable(renderer, {
    id: "archived-save", width: 10, height: 1, focusable: true,
  })
  Reflect.set(archivedSave, "disabled", true)
  archive.add(archivedSave)
  const firstGroup = new BoxRenderable(renderer, { id: "first-group", width: 20, height: 2 })
  firstGroup.add(new BoxRenderable(renderer, {
    id: "unique-child", width: 10, height: 1, focusable: true,
  }))
  const secondGroup = new BoxRenderable(renderer, { id: "second-group", width: 20, height: 2 })
  const hide = new BoxRenderable(renderer, {
    id: "hide", width: 10, height: 1, focusable: true,
  })
  renderer.root.add(profile)
  renderer.root.add(archive)
  renderer.root.add(firstGroup)
  renderer.root.add(secondGroup)
  renderer.root.add(hide)
  renderer.root.add(new BoxRenderable(renderer, {
    id: "replace", width: 10, height: 1, focusable: true,
  }))
  await renderOnce()
  const provider = provideTerma(renderer, {
    application: { name: "client-semantic-test" },
    semantics: {
      profile: { role: "dialog", name: "Profile" },
      toolbar: { role: "group", name: "Actions" },
      archive: { role: "dialog", name: "Archive" },
      submit: { role: "button", name: "Save Changes" },
      "archived-save": { role: "button", name: "Save Changes" },
      "first-group": { role: "group", name: "Duplicate scope" },
      "second-group": { role: "group", name: "Duplicate scope" },
      "unique-child": { role: "button", name: "Unique child" },
    },
    actions: {
      focus: true,
      activate: {
        submit: () => { Reflect.set(submit, "disabled", true) },
        hide: () => { submit.visible = false },
        replace: () => {
          submit.destroy()
          submit = makeSubmit()
          toolbar.add(submit)
        },
      },
    },
  })
  if (!await provider.ready) throw new Error("semantic provider did not connect")
  process.stdout.write("semantic fixture ready\\n")
  await new Promise(() => {})
`

// Deliberately place children before parents and interleave their branches.
// A tree walk would return Delete A first, but snapshot array order returns Delete B first.
const collectionApplication = `
  import { provideSemanticSnapshot } from "./src/provider.ts"

  const node = (id, role, element, extra = {}) => ({
    id, role, element, focused: false, disabled: false,
    actions: ["focus", "activate"], ...extra,
  })
  const deleteB = node("delete-b", "button", 4, { label: "Delete", parent: "row-b", disabled: true })
  const deleteA = node("delete-a", "button", 3, { label: "Delete", parent: "row-a" })
  let nodes = [
    deleteB,
    node("row-a", "row", 1, { label: "A" }),
    deleteA,
    node("row-b", "row", 2, { label: "B" }),
    node("account-a", "text", 8, { label: "Personal Account", parent: "row-a" }),
    node("alert-b", "alert", 9, { label: "Blocked", parent: "row-b" }),
    node("account-a-copy", "text", 10, { label: "Personal Account", parent: "row-a" }),
    node("reorder", "control", 5),
    node("replace-b", "control", 6),
    node("remove-b", "control", 7),
  ]
  const provider = provideSemanticSnapshot({
    application: { name: "client-collection-test" },
    snapshot: () => ({ format: "terma-semantic-snapshot-v1", nodes }),
    action: ({ action, control, element }, assertCurrent) => {
      assertCurrent()
      const current = nodes.find((item) => item.id === control)
      if (!current || current.disabled || (element !== undefined && current.element !== element)) {
        throw new Error("unavailable or stale control")
      }
      const receipt = { action, control, element: current.element }
      if (action === "focus") {
        for (const item of nodes) item.focused = item === current
      } else if (control === "reorder") {
        nodes.reverse()
      } else if (control === "replace-b") {
        deleteB.element += 100
        deleteB.disabled = false
      } else if (control === "remove-b") {
        nodes = nodes.filter((item) => item.id !== "row-b" && item.parent !== "row-b")
      } else {
        current.disabled = true
      }
      provider.notify("updated", control)
      return receipt
    },
  })
  if (!await provider.ready) throw new Error("semantic provider did not connect")
  await new Promise(() => {})
`

async function launchSemantic(client = terminal, application = semanticApplication, readyControl = "submit") {
  const session = await client.launch({
    command: [process.execPath, "--eval", application],
    cwd: resolve(import.meta.dir, "../../opentui"),
    host: "opentui",
  })
  try {
    await session.semantic.waitFor(readyControl, "available", { timeoutMs: 2_000 })
    return session
  } catch (error) {
    await session.stop()
    throw error
  }
}

describe("semantic controls", () => {
  test("uses only the assertion receipt for private negated matcher diagnostics", async () => {
    const selector = {
      role: "private-role", name: "private-label", within: [{ control: "private-scope" }],
      has: { control: "private-descendant" },
    }
    for (const state of ["available", "absent", "enabled", "disabled", "focused", "unfocused"] as const) {
      for (const target of ["private-control", selector]) {
        const methods: string[] = []
        const semantic = new Semantic(async <const R extends Parameters<DriverRequest>>(...[method]: R) => {
          methods.push(method)
          return {
            state, pane: 0, control: "private-control",
            ...(state === "absent" ? {} : { element: 73 }),
          } as DriverResult<R[0]>
        }, "private-session")
        const result = await termaMatchers.toHaveSemanticState.call({ isNot: true }, semantic, target, state)
        expect(result.pass).toBe(true)
        const message = result.message()
        expect(message).toContain(`not to be ${state}; observed ${state} on pane 0`)
        if (state === "absent") expect(message).not.toContain("element")
        else expect(message).toContain("element 73")
        expect(message).not.toContain("private-")
        expect(message).not.toContain("Artifacts:")
        expect(methods).toEqual(["assertSemantic"])
      }
    }
    for (const count of [0, 2]) {
      for (const target of ["private-control", selector]) {
        const methods: string[] = []
        const semantic = new Semantic(async <const R extends Parameters<DriverRequest>>(...[method]: R) => {
          methods.push(method)
          return { pane: 0, count } as DriverResult<R[0]>
        }, "private-session")
        const result = await termaMatchers.toHaveCount.call({ isNot: true }, semantic, target, count)
        expect(result.pass).toBe(true)
        const message = result.message()
        expect(message).toContain(`not to have count ${count}; observed count ${count} on pane 0`)
        expect(message).not.toContain("private-")
        expect(message).not.toContain("Artifacts:")
        expect(methods).toEqual(["assertSemanticCount"])
      }
    }
  })

  test("preserves private selector stage diagnostics in positive matcher failures", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const count = await termaMatchers.toHaveCount(session.getByRole("button", { name: "Delete" }), 3)
    const target = await termaMatchers.toHaveSemanticState(
      session.getByRole("button", { name: "Missing" }), "available",
    )
    const scope = await termaMatchers.toHaveSemanticState(
      session.getByRole("row").filter({ hasNot: session.getByRole("button") }).getByLabel("Delete"),
      "available",
    )
    for (const [result, diagnostic] of [
      [count, "; target: role 2, name 2"],
      [target, "; target: role 2, name 0"],
      [scope, "; scope 1: role 2, hasNot 0"],
    ] as const) {
      expect(result.pass).toBe(false)
      const message = result.message()
      expect(message).toContain(diagnostic)
      for (const privateValue of ["Delete", "Missing", "button", "row-a", "row-b", "delete-a", "delete-b"]) {
        expect(message).not.toContain(privateValue)
      }
    }
  })

  test("asserts exact collection counts including disabled members, indexed scopes, and zero", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const deletes = session.getByLabel("Delete")
    expect(await deletes.assertCount(2)).toEqual({ pane: 0, count: 2 })
    expect(await deletes.waitForCount(2)).toEqual({ pane: 0, count: 2 })
    expect(await session.semantic.assertCount("delete-b", 1)).toEqual({ pane: 0, count: 1 })
    expect(await session.semantic.waitForCount("missing", 0)).toEqual({ pane: 0, count: 0 })
    expect(await deletes.nth(2).assertCount(0)).toEqual({ pane: 0, count: 0 })
    expect(await session.getByRole("row").nth(1).getByLabel("Delete").assertCount(1))
      .toEqual({ pane: 0, count: 1 })
    expect(await session.getByLabel("Missing").getByLabel("Delete").assertCount(0))
      .toEqual({ pane: 0, count: 0 })
    expect((await termaMatchers.toHaveCount(deletes, 2)).pass).toBe(true)
    expect((await termaMatchers.toHaveCount(session, deletes.target, 2)).pass).toBe(true)
    expect((await termaMatchers.toHaveCount(session.semantic, "missing", 0)).pass).toBe(true)
    expect((await termaMatchers.toHaveCount.call({ isNot: true }, deletes, 3)).pass).toBe(false)
    const negated = await termaMatchers.toHaveCount.call({ isNot: true }, deletes, 2)
    expect(negated.pass).toBe(true)
    expect(negated.message()).toContain("observed count 2 on pane 0")
    expect(negated.message()).not.toContain("Delete")
    await expect(deletes.assertCount(3)).rejects.toMatchObject({ code: "SEMANTIC_MISMATCH" })
    for (const operation of [
      () => session.getByRole("row").getByLabel("Delete").assertCount(2),
      () => session.getByRole("row").getByLabel("Missing").waitForCount(0, { timeoutMs: 100 }),
      () => termaMatchers.toHaveCount.call(
        { isNot: true }, session.getByRole("row").getByLabel("Delete"), 2,
      ),
    ]) {
      await expect(operation()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    }
    await expect(deletes.waitForCount(3, { timeoutMs: 150 })).rejects.toMatchObject({
      code: "REQUEST_FAILED",
      message: expect.stringMatching(/count 3; last observed count 2/),
    })
  })

  test("shares semantic events across overlapping count and state waits without blocking actions", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const deletes = session.getByLabel("Delete")
    let settled = false
    const fewer = deletes.waitForCount(1, { timeoutMs: 2_000 }).then((result) => {
      settled = true
      return result
    })
    const noSecondRow = session.getByRole("row").nth(1).getByLabel("Delete")
      .waitForCount(0, { timeoutMs: 2_000 })
    const removed = session.semantic.waitForCount("delete-b", 0, { timeoutMs: 2_000 })
    const focused = session.locator("delete-a").waitFor("focused", { timeoutMs: 2_000 })
    await session.status()
    expect(settled).toBe(false)
    await session.locator("delete-a").focus()
    expect(await focused).toMatchObject({ control: "delete-a", state: "focused" })
    expect(settled).toBe(false)
    await session.locator("remove-b").click()
    expect(await Promise.all([fewer, noSecondRow, removed])).toEqual([
      { pane: 0, count: 1 }, { pane: 0, count: 0 }, { pane: 0, count: 0 },
    ])
    expect(await deletes.assertCount(1)).toEqual({ pane: 0, count: 1 })
  })

  test("rejects invalid exact counts and bounded deadlines, including negated matchers", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const rows = session.getByRole("row")
    for (const count of [null, "2", false, -1, 0.5, Number.NaN, Infinity, 0x1_0000_0000]) {
      for (const operation of [
        () => rows.assertCount(count as never),
        () => rows.waitForCount(count as never),
        () => session.semantic.assertCount(rows.target, count as never),
        () => session.semantic.waitForCount(rows.target, count as never),
        () => termaMatchers.toHaveCount.call({ isNot: true }, rows, count as never),
      ]) {
        await expect(operation()).rejects.toBeInstanceOf(RangeError)
      }
    }
    for (const value of [null, "1", 0, -1, 30_001, 1.5, Number.NaN, Infinity]) {
      await expect(rows.assertCount(2, { deadlineMs: value as never })).rejects.toBeInstanceOf(RangeError)
      await expect(rows.waitForCount(2, { timeoutMs: value as never })).rejects.toBeInstanceOf(RangeError)
      await expect(rows.first().assert("available", { deadlineMs: value as never })).rejects.toBeInstanceOf(RangeError)
      await expect(rows.first().waitFor("enabled", { timeoutMs: value as never })).rejects.toBeInstanceOf(RangeError)
      await expect(rows.first().click({ deadlineMs: value as never })).rejects.toBeInstanceOf(RangeError)
    }
    await expect(rows.assertCount(0xffff_ffff)).rejects.toMatchObject({ code: "SEMANTIC_MISMATCH" })
    expect(await rows.assertCount(2)).toEqual({ pane: 0, count: 2 })
  })

  test("reads ordered snapshot membership without strict-target ambiguity or state filtering", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const deletes = session.getByRole("button", { name: "Delete" })
    const items = await session.semantic.all(deletes.target, { deadlineMs: 1_000 })
    expect(items).toEqual([
      { control: "delete-b", element: 4, disabled: true, focused: false },
      { control: "delete-a", element: 3, disabled: false, focused: false },
    ])
    expect(await deletes.count()).toBe(2)
    expect((await deletes.all()).map((item) => item.control)).toEqual(["delete-b", "delete-a"])
    expect(await session.semantic.count("delete-b")).toBe(1)
    expect((await session.locator("delete-b").all()).map((item) => item.control)).toEqual(["delete-b"])
    expect(await session.semantic.all("missing")).toEqual([])
    expect(await session.locator("missing").count()).toBe(0)
    expect(await session.locator("missing").all()).toEqual([])
    expect(await deletes.nth(0).count()).toBe(1)
    expect(await session.semantic.all({ name: "Delete", index: 1 })).toEqual([items[1]!])
    expect(await deletes.nth(2).count()).toBe(0)
    expect(await deletes.nth(0xffff_ffff).all()).toEqual([])
    expect(await deletes.nth(2).assert("absent")).toEqual({ pane: 0, state: "absent" })
    expect(await deletes.nth(2).waitFor("absent", { timeoutMs: 100 })).toEqual({ pane: 0, state: "absent" })
    await expect(deletes.nth(2).click()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    expect(await session.getByLabel("Missing").getByLabel("Delete").all()).toEqual([])
    expect(await session.getByRole("row").nth(2).getByLabel("Delete").count()).toBe(0)
    expect(await session.getByRole("row", { name: "A" }).getByRole("row").count()).toBe(0)
    expect(await session.getByRole("row", { name: "A" }).getByLabel("Delete").count()).toBe(1)
    for (const operation of [
      () => session.getByRole("row").getByLabel("Delete").count(),
      () => session.getByRole("row").getByLabel("Missing").all(),
      () => session.getByRole("row").getByLabel("Delete").nth(0).all(),
    ]) {
      await expect(operation()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    }
    await expect(deletes.nth(0).assert("enabled")).rejects.toMatchObject({ code: "SEMANTIC_MISMATCH" })
    await expect(deletes.nth(0).focus()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    expect(await deletes.nth(0).assert("disabled")).toMatchObject({ control: "delete-b" })
    expect(await deletes.nth(1).assert("enabled")).toMatchObject({ control: "delete-a" })
  })

  test("re-resolves indexed scopes live while collection members retain exact IDs without implicit guards", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const deletes = session.getByLabel("Delete")
    const items = await session.semantic.all(deletes.target)
    const members = await deletes.all()
    const firstRowDelete = session.getByRole("row").nth(0).getByLabel("Delete")
    const rawIndexedRow = new SemanticLocator(session, { role: "row", index: 1 })
    expect(await rawIndexedRow.getByLabel("Delete").assert("disabled")).toMatchObject({ control: "delete-b" })
    const rawIndexedScope = new SemanticLocator(session, {
      name: "Delete", within: [{ role: "row", index: 1 }],
    }).nth(0)
    expect(await rawIndexedScope.assert("disabled")).toMatchObject({ control: "delete-b" })
    const first = await firstRowDelete.waitFor("enabled", { timeoutMs: 2_000 })
    expect(first.control).toBe("delete-a")
    await firstRowDelete.focus(first)
    expect((await termaMatchers.toHaveSemanticState(firstRowDelete, "focused", first)).pass).toBe(true)
    await session.locator("reorder").click()
    expect((await session.semantic.all(deletes.target)).map((item) => item.control)).toEqual(["delete-a", "delete-b"])
    expect(await firstRowDelete.assert("disabled")).toMatchObject({ control: "delete-b", element: 4 })
    await expect(firstRowDelete.focus(first)).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    expect((await members[1]!.assert("focused")).control).toBe("delete-a")
    const enabled = firstRowDelete.waitFor("enabled", { timeoutMs: 2_000 })
    await session.locator("replace-b").click()
    const current = await enabled
    expect(current).toMatchObject({ control: "delete-b", element: 104 })
    await expect(firstRowDelete.focus(first)).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(firstRowDelete.click(items[0])).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(members[0]!.click(items[0])).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    expect(await firstRowDelete.click(current)).toEqual({ action: "activate", control: "delete-b", element: 104 })
    expect(await firstRowDelete.waitFor("disabled")).toMatchObject({ control: "delete-b", element: 104 })
    await session.locator("replace-b").click()
    expect(await members[0]!.click()).toEqual({ action: "activate", control: "delete-b", element: 204 })
    await session.locator("remove-b").click()
    expect(await members[0]!.count()).toBe(0)
    expect(await rawIndexedRow.getByLabel("Delete").all()).toEqual([])
    expect(await firstRowDelete.assert("enabled")).toMatchObject({ control: "delete-a", element: 3 })
    expect(await deletes.count()).toBe(1)
  })

  test("filters candidates by exact name and strict relative descendants with AND semantics", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const rows = session.getByRole("row")
    const personal = session.getByLabel("Personal Account")
    const alerts = session.getByRole("alert")
    expect((await rows.filter({ has: session.getByLabel("Delete") }).all()).map((item) => item.control))
      .toEqual(["row-a", "row-b"])
    expect((await rows.filter({ has: session.locator("delete-b") }).all()).map((item) => item.control))
      .toEqual(["row-b"])
    expect((await rows.filter({ hasNot: alerts }).all()).map((item) => item.control)).toEqual(["row-a"])
    const account = rows.filter({ has: personal }).filter({ name: "A", hasNot: alerts })
    expect(await account.assert("available")).toMatchObject({ control: "row-a" })
    expect(await account.last().getByLabel("Delete").assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await rows.filter({ name: "B", has: personal }).count()).toBe(0)
    expect(await rows.filter({ has: personal, hasNot: personal }).count()).toBe(0)
    expect(await rows.filter({ has: session.getByRole("row") }).count()).toBe(0)
    expect(await rows.filter({ has: session.locator("row-a") }).count()).toBe(0)
    expect(await rows.filter({ has: session.locator("reorder") }).count()).toBe(0)
    expect(await session.getByRole("button").filter({ has: rows }).count()).toBe(0)
    for (const name of ["a", " A ", "Personal Account"]) {
      expect(await rows.filter({ name }).count()).toBe(0)
    }
    expect(await session.getByRole("button").filter({ name: "Delete" }).count()).toBe(2)
  })

  test("resolves nested relative scopes inside each candidate and preserves filtered descendant scopes", async () => {
    await using session = await launchSemantic()
    const saves = session.getByLabel("Save Changes")
    const actions = session.getByRole("group").filter({ has: saves })
    const relativeSave = actions.last().getByRole("button")
    const profile = session.getByRole("dialog").filter({ has: relativeSave })
    expect(await profile.assert("available")).toMatchObject({ control: "profile" })
    expect(await session.getByRole("dialog").filter({
      has: session.getByRole("group").getByLabel("Save Changes"),
    }).count()).toBe(1)
    expect(await session.getByRole("dialog").filter({
      hasNot: session.getByRole("group").getByLabel("Save Changes"),
    }).assert("available")).toMatchObject({ control: "archive" })
    const save = profile.getByRole("group").filter({ name: "Actions", has: saves })
      .first().getByRole("button", { name: "Save Changes" })
    expect(await save.assertCount(1)).toEqual({ pane: 0, count: 1 })
    expect(await save.focus()).toMatchObject({ action: "focus", control: "submit" })
    expect(await save.assert("focused")).toMatchObject({ control: "submit" })
    expect(await session.semantic.count({
      role: "dialog",
      has: { role: "button", within: [{ role: "group", has: { name: "Save Changes" }, last: true }] },
    })).toBe(1)
    expect(await session.semantic.count({
      role: "button",
      within: [{ role: "dialog", has: { control: "submit" }, hasNot: { role: "alert" }, last: true }],
    })).toBe(1)
  })

  test("re-resolves first and last after collection reordering and removal without filtering state", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const deletes = session.getByLabel("Delete")
    const first = deletes.first()
    const last = deletes.last()
    const rows = session.getByRole("row").filter({ has: deletes })
    const firstRowDelete = rows.first().getByLabel("Delete")
    const lastRowDelete = rows.last().getByLabel("Delete")
    expect(await first.assert("disabled")).toMatchObject({ control: "delete-b" })
    expect(await last.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await firstRowDelete.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await lastRowDelete.assert("disabled")).toMatchObject({ control: "delete-b" })
    await expect(first.focus()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    const original = await last.assert("available")
    await session.locator("reorder").click()
    expect(await first.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await last.assert("disabled")).toMatchObject({ control: "delete-b" })
    expect(await firstRowDelete.assert("disabled")).toMatchObject({ control: "delete-b" })
    expect(await lastRowDelete.assert("enabled")).toMatchObject({ control: "delete-a" })
    await expect(last.focus(original)).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await session.locator("remove-b").click()
    expect(await first.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await last.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await firstRowDelete.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await lastRowDelete.assert("enabled")).toMatchObject({ control: "delete-a" })
    expect(await session.getByLabel("Missing").last().count()).toBe(0)
    expect(await session.getByLabel("Missing").last().waitFor("absent")).toEqual({ pane: 0, state: "absent" })
    expect(await session.semantic.count({ role: "row", index: 0, last: false })).toBe(1)
  })

  test("shares filtered count and state waits with actions that change the same snapshot", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const blockedRows = session.getByRole("row").filter({ has: session.getByRole("alert") })
    const blockedDelete = blockedRows.last().getByRole("button", { name: "Delete" })
    expect(await blockedRows.assertCount(1)).toEqual({ pane: 0, count: 1 })
    const enabled = blockedDelete.waitFor("enabled", { timeoutMs: 2_000 })
    const removed = blockedRows.waitForCount(0, { timeoutMs: 2_000 })
    const absent = blockedDelete.waitFor("absent", { timeoutMs: 2_000 })
    await session.locator("replace-b").click()
    const current = await enabled
    expect(current).toMatchObject({ control: "delete-b", element: 104 })
    const disabled = blockedDelete.waitFor("disabled", { timeoutMs: 2_000 })
    expect(await blockedDelete.click(current)).toEqual({
      action: "activate", control: "delete-b", element: 104,
    })
    expect(await disabled).toMatchObject({ control: "delete-b", element: 104 })
    await session.locator("remove-b").click()
    expect(await removed).toEqual({ pane: 0, count: 0 })
    expect(await absent).toEqual({ pane: 0, state: "absent" })
    expect(await session.getByRole("row").filter({ hasNot: session.getByRole("alert") }).count()).toBe(1)
  })

  test("rejects empty filters, foreign or malformed relative locators, and conflicting clauses", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    await using other = await launchSemantic(terminal, collectionApplication, "row-a")
    const rows = session.getByRole("row")
    const personal = session.getByLabel("Personal Account")
    const alert = session.getByRole("alert")
    for (const options of [
      undefined, null, false, [], {}, { unknown: true },
      { name: "" }, { name: null }, { name: "é".repeat(129) },
      { has: undefined }, { has: null }, { has: "account-a" }, { has: { name: "Personal Account" } },
      { hasNot: undefined }, { hasNot: null }, { hasNot: {} },
      { has: other.getByLabel("Personal Account") }, { hasNot: other.getByRole("alert") },
      { name: "A", unknown: true }, { has: personal, hasNot: other.getByRole("alert") },
    ]) {
      expect(() => rows.filter(options as never)).toThrow(TypeError)
    }
    for (const construct of [
      () => rows.filter({ name: "A" }).filter({ name: "B" }),
      () => session.getByLabel("A").filter({ name: "B" }),
      () => rows.filter({ has: personal }).filter({ has: alert }),
      () => rows.filter({ has: personal }).filter({ has: personal }),
      () => rows.filter({ hasNot: alert }).filter({ hasNot: personal }),
      () => rows.filter({ hasNot: alert }).filter({ hasNot: alert }),
      () => session.locator("row-a").filter({ name: "A" }),
      () => rows.first().filter({ name: "A" }),
      () => rows.last().filter({ has: personal }),
      () => rows.nth(0).filter({ hasNot: alert }),
    ]) {
      expect(construct).toThrow(TypeError)
    }
    expect(await rows.filter({ name: "A" }).filter({ has: personal }).filter({ hasNot: alert }).count()).toBe(1)
  })

  test("rejects repeated positions and malformed raw descendant filters without broadening targets", async () => {
    await using session = await launchSemantic(terminal, collectionApplication, "row-a")
    const rows = session.getByRole("row")
    for (const positioned of [rows.first(), rows.last(), rows.nth(0), session.locator("row-a")]) {
      expect(() => positioned.first()).toThrow(TypeError)
      expect(() => positioned.last()).toThrow(TypeError)
      expect(() => positioned.nth(0)).toThrow(TypeError)
    }
    for (const selector of [
      { role: "row", index: 0, last: true },
      { role: "row", last: null },
      { role: "row", last: 1 },
      { role: "row", has: null },
      { role: "row", hasNot: {} },
      { role: "row", has: { name: "" } },
      { role: "row", has: { control: "delete-a", last: true } },
      { role: "row", hasNot: { control: "delete-a", has: { role: "button" } } },
      { role: "row", has: { role: "button", unknown: true } },
      { role: "row", has: { role: "button", within: [{ control: "row-a", index: 0 }] } },
      { role: "button", within: [{ role: "row", index: 0, last: true }] },
      { role: "button", within: [{ control: "row-a", hasNot: { role: "alert" } }] },
    ]) {
      expect(() => new SemanticLocator(session, selector as never)).toThrow(TypeError)
      await expect(session.semantic.count(selector as never)).rejects.toBeInstanceOf(TypeError)
      await expect(session.semantic.activate(selector as never)).rejects.toBeInstanceOf(TypeError)
    }
    expect(await rows.filter({ has: session.locator("delete-a") }).first().assert("available"))
      .toMatchObject({ control: "row-a" })
  })

  test("rejects malformed indexes and read deadlines before transferring a request", async () => {
    await using session = await launchSemantic()
    const buttons = session.getByRole("button")
    for (const index of [null, "0", false, -1, 0.5, Number.NaN, Infinity, 0x1_0000_0000]) {
      expect(() => buttons.nth(index as never)).toThrow(RangeError)
      for (const target of [
        { role: "button", index },
        { role: "button", within: [{ role: "dialog", index }] },
      ]) {
        expect(() => new SemanticLocator(session, target as never)).toThrow(RangeError)
        for (const operation of [
          () => session.semantic.count(target as never),
          () => session.semantic.all(target as never),
          () => session.semantic.activate(target as never),
          () => session.semantic.focus(target as never),
          () => session.semantic.assert(target as never, "absent"),
          () => session.semantic.waitFor(target as never, "absent"),
        ]) {
          await expect(operation()).rejects.toBeInstanceOf(RangeError)
        }
      }
    }
    expect(() => session.locator("submit").nth(0)).toThrow(TypeError)
    expect(() => buttons.nth(0).nth(1)).toThrow(TypeError)
    expect(() => new SemanticLocator(session, { role: "button", index: 0 }).nth(1)).toThrow(TypeError)
    for (const target of [
      { control: "submit", index: 0 },
      { role: "button", control: "submit", index: 0 },
      { role: "button", within: [{ control: "profile", index: 0 }] },
      { role: "button", within: [{ control: "profile", index: null }] },
    ]) {
      await expect(session.semantic.all(target as never)).rejects.toBeInstanceOf(TypeError)
      await expect(session.semantic.activate(target as never)).rejects.toBeInstanceOf(TypeError)
    }
    for (const deadlineMs of [null, "1", 0, -1, 30_001, 1.5, Number.NaN, Infinity]) {
      await expect(buttons.count({ deadlineMs: deadlineMs as never })).rejects.toBeInstanceOf(RangeError)
      await expect(session.semantic.all("submit", { deadlineMs: deadlineMs as never })).rejects.toBeInstanceOf(RangeError)
    }
    expect(await session.locator("submit").assert("unfocused")).toMatchObject({ control: "submit" })
    expect(await session.locator("submit").assert("enabled")).toMatchObject({ control: "submit" })
  })

  test("discovers exact accessible names and scopes through metadata-tagged containers", async () => {
    await using session = await launchSemantic()
    const profile = session.getByRole("dialog", { name: "Profile" })
    expect(await profile.assert("available")).toMatchObject({ control: "profile", element: expect.any(Number) })
    const save = profile.getByRole("button", { name: "Save Changes" })
    const receipt = await save.waitFor("enabled", { timeoutMs: 2_000 })
    expect(receipt).toEqual({
      control: "submit", pane: 0, state: "enabled", element: expect.any(Number),
    })
    expect(await session.locator("profile").getByLabel("Save Changes").assert("enabled")).toEqual(receipt)
    expect((await termaMatchers.toHaveSemanticState(session, {
      role: "button", name: "Save Changes", within: [{ control: "profile" }],
    }, "enabled")).pass).toBe(true)
    expect(await profile.getByRole("group", { name: "Actions" }).getByLabel("Save Changes").assert("enabled"))
      .toEqual(receipt)
    await save.focus(receipt)
    expect((await termaMatchers.toHaveSemanticState(save, "focused")).pass).toBe(true)
    const disabled = save.waitFor("disabled", { timeoutMs: 2_000 })
    expect(await save.click(receipt)).toEqual({
      action: "activate", control: "submit", element: receipt.element,
    })
    expect(await disabled).toEqual({ ...receipt, state: "disabled" })
    expect((await termaMatchers.toHaveSemanticState.call({ isNot: true }, save, "enabled")).pass).toBe(false)

    for (const missing of [
      session.getByLabel("Save"),
      session.getByLabel("save changes"),
      session.getByLabel(" Save Changes "),
      session.getByRole("dialog", { name: "Save Changes" }),
      session.getByRole("Button", { name: "Save Changes" }),
      session.getByRole("dialog", { name: "Missing" }).getByLabel("Save Changes"),
      session.locator("missing").getByLabel("Save Changes"),
      profile.getByLabel("Profile"),
    ]) {
      expect(await missing.assert("absent")).toEqual({ state: "absent", pane: 0 })
      expect(await missing.waitFor("absent", { timeoutMs: 2_000 })).toEqual({ state: "absent", pane: 0 })
    }
  })

  test("rejects ambiguous targets and scopes before state or element filtering, including negation", async () => {
    await using session = await launchSemantic()
    const { element } = await session.locator("submit").assert("available")
    const duplicate = session.getByRole("button", { name: "Save Changes" })
    for (const operation of [
      () => duplicate.click({ element }),
      () => duplicate.focus(),
      () => duplicate.assert("enabled", { element }),
      () => duplicate.assert("disabled"),
      () => duplicate.assert("absent"),
      () => duplicate.waitFor("enabled", { timeoutMs: 100 }),
      () => termaMatchers.toHaveSemanticState(duplicate, "enabled"),
      () => termaMatchers.toHaveSemanticState.call({ isNot: true }, duplicate, "enabled"),
      () => session.getByRole("group").getByLabel("Unique child").assert("available"),
      () => session.getByLabel("Duplicate scope").getByLabel("Missing").assert("absent"),
    ]) {
      await expect(operation()).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    }
    try {
      await session.getByRole("button").assert("available")
      throw new Error("expected an ambiguous role to fail")
    } catch (error) {
      expect(error).toMatchObject({ code: "REQUEST_FAILED" })
      expect((error as Error).message).not.toContain("Save Changes")
      expect((error as Error).message).not.toContain("Unique child")
    }
    expect(await session.locator("submit").assert("unfocused")).toMatchObject({ element })
    expect(await session.locator("submit").assert("enabled")).toMatchObject({ element })
  })

  test("rejects invalid selector construction instead of broadening the query", async () => {
    await using session = await launchSemantic()
    for (const construct of [
      () => session.getByRole(""),
      () => session.getByRole(undefined as unknown as string, { name: "Save Changes" }),
      () => session.getByRole("button", { name: "" }),
      () => session.getByLabel(""),
      () => session.getByLabel("é".repeat(129)),
      () => session.getByRole("é".repeat(129)),
      () => session.getByLabel("Profile").getByRole("", { name: "Save Changes" }),
      () => session.getByLabel("Profile").getByLabel(""),
    ]) {
      expect(construct).toThrow(TypeError)
    }
    for (const selector of [
      {}, { name: "" }, { role: "", name: "Save Changes" },
      { role: "button", within: [{ role: "" }] },
      { role: "button", within: [{ control: "profile", name: "Profile" }] },
    ]) {
      await expect(session.semantic.assert(selector as never, "absent")).rejects.toBeInstanceOf(TypeError)
    }
    let nested = session.getByLabel("Profile")
    for (let depth = 0; depth < 8; depth++) nested = nested.getByLabel("nested")
    expect(() => nested.getByLabel("too deep")).toThrow(TypeError)
    expect(await session.getByLabel("é".repeat(128)).assert("absent")).toEqual({ state: "absent", pane: 0 })
    expect(await session.locator("submit").assert("enabled")).toMatchObject({ control: "submit" })
  })

  test("locators follow the ID across replacements unless an element guard pins the target", async () => {
    await using session = await launchSemantic()
    const submit = session.locator("submit")
    const discovered = session.getByLabel("Profile").getByRole("button", { name: "Save Changes" })
    const { element } = await submit.waitFor("enabled")
    expect((await discovered.assert("enabled")).element).toBe(element)
    await session.locator("replace").click()
    await expect(submit.click({ element })).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(discovered.click({ element })).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(termaMatchers.toHaveSemanticState(submit, "enabled", { element }))
      .rejects.toMatchObject({ code: "REQUEST_FAILED" })
    const current = await submit.assert("enabled")
    expect(current.element).not.toBe(element)
    expect(await discovered.assert("enabled")).toEqual(current)
    await submit.focus(current)
    expect((await termaMatchers.toHaveSemanticState(submit, "focused", current)).pass).toBe(true)
    const disabled = submit.waitFor("disabled", current)
    expect(await submit.click(current)).toEqual({
      action: "activate", control: "submit", element: current.element,
    })
    expect((await disabled).element).toBe(current.element)
  })

  test("runs guarded actions while state waits are pending and returns exact receipts", async () => {
    await using session = await launchSemantic()
    const present = await session.semantic.assert("submit", "available")
    expect(present).toEqual({
      control: "submit", state: "available", pane: 0, element: expect.any(Number),
    })
    const guard = { element: present.element }
    let focused = false
    const focusWait = session.semantic.waitFor("submit", "focused", {
      ...guard, timeoutMs: 2_000,
    }).then((receipt) => {
      focused = true
      return receipt
    })
    await session.status()
    expect(focused).toBe(false)
    expect(await session.semantic.focus("submit", guard)).toEqual({
      action: "focus", control: "submit", element: present.element,
    })
    expect(await focusWait).toEqual({ ...present, state: "focused" })

    const disabled = session.semantic.waitFor("submit", "disabled", {
      ...guard, timeoutMs: 2_000,
    })
    expect(await session.semantic.activate("submit", guard)).toEqual({
      action: "activate", control: "submit", element: present.element,
    })
    expect(await disabled).toEqual({ ...present, state: "disabled" })

    const absent = session.semantic.waitFor("submit", "absent", { timeoutMs: 2_000 })
    await session.semantic.activate("hide")
    expect(await absent).toEqual({ control: "submit", state: "absent", pane: 0 })
    expect(await session.semantic.assert("submit", "absent")).toEqual({
      control: "submit", state: "absent", pane: 0,
    })
  })

  test("does not classify stale or missing element guards as state mismatches", async () => {
    await using session = await launchSemantic()
    const { element } = await session.semantic.assert("submit", "available")
    const stale = { element: element + 1 }
    for (const operation of [
      () => session.semantic.focus("submit", stale),
      () => session.semantic.activate("submit", stale),
      () => session.semantic.assert("submit", "focused", stale),
      () => session.semantic.waitFor("submit", "focused", stale),
      () => session.semantic.focus("missing", { element }),
      () => session.semantic.assert("missing", "focused", { element }),
      () => termaMatchers.toHaveSemanticState(session, "submit", "focused", stale),
      () => termaMatchers.toHaveSemanticState(session, "missing", "focused", { element }),
    ]) {
      await expect(operation()).rejects.toMatchObject({ name: "TermaError", code: "REQUEST_FAILED" })
    }
    await expect(
      session.semantic.assert("missing", "absent", { element }),
    ).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    expect(await session.semantic.assert("submit", "unfocused", { element })).toEqual({
      control: "submit", state: "unfocused", pane: 0, element,
    })
  })

  test("rejects unsafe numeric options locally without dispatching actions", async () => {
    await using session = await launchSemantic()
    const unsafe = [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, 1.5, Number.MAX_SAFE_INTEGER + 1]
    for (const value of unsafe) {
      for (const operation of [
        () => session.semantic.focus("submit", { element: value }),
        () => session.semantic.focus("submit", { deadlineMs: value }),
        () => session.semantic.activate("submit", { element: value }),
        () => session.semantic.activate("submit", { deadlineMs: value }),
        () => session.semantic.assert("submit", "available", { element: value }),
        () => session.semantic.assert("submit", "available", { deadlineMs: value }),
        () => session.semantic.waitFor("submit", "available", { element: value }),
        () => session.semantic.waitFor("submit", "available", { timeoutMs: value }),
      ]) {
        await expect(operation()).rejects.toBeInstanceOf(RangeError)
      }
    }
    await session.semantic.assert("submit", "unfocused")
    await session.semantic.assert("submit", "enabled")
    expect(await session.semantic.focus("submit")).toMatchObject({ action: "focus", control: "submit" })
  })

  test("rejects a guarded wait on stop while its control is missing", async () => {
    await using session = await launchSemantic()
    const { element } = await session.semantic.assert("submit", "enabled")
    await session.semantic.activate("hide")
    await session.semantic.waitFor("submit", "absent")
    const stopped = session.semantic.waitFor("submit", "focused", { element }).catch((error: unknown) => error)
    await session.status()
    await session.stop()
    expect(await stopped).toMatchObject({
      code: "REQUEST_FAILED",
      message: expect.stringContaining("session stopped"),
    })
  })

  test("does not treat a missing provider as an absent control", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "IFS= read -r line"],
      host: "opentui",
    })
    await expect(
      session.semantic.assert("missing", "absent", { deadlineMs: 25 }),
    ).rejects.toMatchObject({ name: "TermaError", code: "REQUEST_FAILED" })
    await expect(
      session.semantic.waitFor("missing", "absent", { timeoutMs: 25 }),
    ).rejects.toMatchObject({ code: "REQUEST_FAILED", message: expect.stringContaining("timed out") })
    await expect(
      termaMatchers.toHaveSemanticState(session, "missing", "absent", { deadlineMs: 25 }),
    ).rejects.toMatchObject({ name: "TermaError", code: "REQUEST_FAILED" })
    await expect(
      session.semantic.count("missing", { deadlineMs: 25 }),
    ).rejects.toMatchObject({ name: "TermaError", code: "REQUEST_FAILED" })
    await expect(
      session.getByRole("button").nth(0).all({ deadlineMs: 25 }),
    ).rejects.toMatchObject({ name: "TermaError", code: "REQUEST_FAILED" })
    await expect(
      session.locator("missing").assertCount(0, { deadlineMs: 25 }),
    ).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(
      session.semantic.waitForCount({ role: "row" }, 0, { timeoutMs: 25 }),
    ).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(
      termaMatchers.toHaveCount.call({ isNot: true }, session.getByRole("row"), 0, { deadlineMs: 25 }),
    ).rejects.toMatchObject({ code: "REQUEST_FAILED" })
  })

  test("redacted semantic evidence contains only the assertion facts, even when recording", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-redacted-"))
    try {
      await using reporting = await Terma.make({
        binaryPath, artifacts: { directory, semantic: "redacted", includeRecording: true, includeTranscript: true },
      })
      await using session = await reporting.launch({
        command: [process.execPath, "--eval", `console.log("PRIVATE OUTPUT");${semanticApplication}`],
        cwd: resolve(import.meta.dir, "../../opentui"), host: "opentui",
        record: "on-failure", env: { PRIVATE_TOKEN: "PRIVATE VALUE" },
      })
      const submit = session.getByLabel("Profile").getByLabel("Save Changes")
      const { element } = await submit.waitFor("enabled")
      const rows = session.getByRole("dialog")
      await termaMatchers.toHaveCount(rows, 2)
      await termaMatchers.toHaveSemanticState.call({ isNot: true }, submit, "focused")
      await termaMatchers.toHaveCount(session.semantic, { role: "dialog" }, 3)
      expect(await readdir(directory)).toEqual([])

      const failures = await Promise.all([
        termaMatchers.toHaveSemanticState(submit, "focused"),
        termaMatchers.toHaveSemanticState(session, "PRIVATE ID", "available"),
        termaMatchers.toHaveCount(rows, 3),
        termaMatchers.toHaveCount.call({ isNot: true }, rows, 2),
        termaMatchers.toHaveSemanticState.call({ isNot: true }, submit, "enabled"),
      ])
      const paths = failures.map((result) => result.message().split("\nArtifacts: ")[1])
      expect(new Set(paths).size).toBe(failures.length)
      const read = async (path: string) => {
        expect(await readdir(path)).toEqual(["semantic.json"])
        return JSON.parse(await readFile(join(path, "semantic.json"), "utf8"))
      }
      expect(await Promise.all(paths.map(read))).toEqual([
        { expected: "focused", negated: false, observed: { kind: "present", element, disabled: false, focused: false } },
        { expected: "available", negated: false, observed: { kind: "absent" } },
        { expected: 3, negated: false, observed: { kind: "count", count: 2 } },
        { expected: 2, negated: true, observed: { kind: "count", count: 2 } },
        { expected: "enabled", negated: true, observed: { kind: "matched", element } },
      ])
      const legacy = new TermaError("SEMANTIC_MISMATCH", "PRIVATE ID from older driver")
      expect(await read((await session.writeSemanticFailure("enabled", legacy))!)).toEqual({
        expected: "enabled", negated: false,
      })
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })

  test("an invalid semantic evidence mode cannot silently enable full captures", async () => {
    await expect(Terma.make({ binaryPath, artifacts: { directory: ".", semantic: "redact" as never } }))
      .rejects.toBeInstanceOf(TypeError)
  })

  test("returns matcher mismatches with configured semantic-state artifacts", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-semantic-artifacts-"))
    try {
      await using reporting = await Terma.make({ binaryPath, artifacts: { directory } })
      await using session = await launchSemantic(reporting)
      const mismatch = await termaMatchers.toHaveSemanticState(session.locator("submit"), "focused")
      expect(mismatch.pass).toBe(false)
      expect(mismatch.message()).toContain(join(directory, "semantic-state"))
      const metadata = JSON.parse(await readFile(join(directory, "semantic-state", "metadata.json"), "utf8"))
      expect(metadata.sessionId).toBe(session.id)
      expect((await readFile(join(directory, "semantic-state", "screen.svg"), "utf8")).startsWith("<svg")).toBe(true)
      expect((await termaMatchers.toHaveSemanticState(session.semantic, "submit", "unfocused")).pass).toBe(true)
      for (const selector of [
        session.getByLabel("Profile").getByLabel("Save Changes"),
        session.getByRole("dialog", { name: "Profile" }).getByRole("button", { name: "Save Changes" }),
        session.locator("profile").getByLabel("Save Changes"),
      ]) {
        const selectorMismatch = await termaMatchers.toHaveSemanticState(selector, "focused")
        expect(selectorMismatch.pass).toBe(false)
        expect(selectorMismatch.message()).toContain(join(directory, "semantic-state"))
        const negated = await termaMatchers.toHaveSemanticState.call({ isNot: true }, selector, "enabled")
        expect(negated.pass).toBe(true)
        expect(negated.message()).toContain(join(directory, "semantic-state"))
        expect(negated.message()).toContain("observed enabled on pane 0, element ")
        for (const privateValue of ["submit", "Profile", "Save Changes", "button", "dialog"]) {
          expect(negated.message()).not.toContain(privateValue)
        }
        expect(JSON.stringify(selector)).not.toContain("command")
        expect(JSON.stringify(selector)).not.toContain("cwd")
      }
      await expect(session.semantic.assert("submit", "focused")).rejects.toMatchObject({
        name: "TermaError", code: "SEMANTIC_MISMATCH",
      })
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })

  test("writes count mismatch and negation artifacts without exposing session configuration", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-semantic-count-artifacts-"))
    try {
      await using reporting = await Terma.make({ binaryPath, artifacts: { directory } })
      await using session = await launchSemantic(reporting, collectionApplication, "row-a")
      const rows = session.getByRole("row")
      const mismatch = await termaMatchers.toHaveCount(rows, 3)
      expect(mismatch.pass).toBe(false)
      expect(mismatch.message()).toContain(join(directory, "semantic-count"))
      expect(mismatch.message()).toMatch(/\b3\b/)
      expect(mismatch.message()).toMatch(/\b2\b/)
      expect(mismatch.message()).not.toContain("command")
      expect(mismatch.message()).not.toContain("cwd")
      const metadata = JSON.parse(await readFile(join(directory, "semantic-count", "metadata.json"), "utf8"))
      expect(metadata.sessionId).toBe(session.id)
      const negated = await termaMatchers.toHaveCount.call({ isNot: true }, rows, 2)
      expect(negated.pass).toBe(true)
      expect(negated.message()).toContain(join(directory, "semantic-count"))
      expect(negated.message()).toContain("observed count 2 on pane 0")
      expect(JSON.stringify(rows)).not.toContain("command")
      expect(JSON.stringify(rows)).not.toContain("cwd")
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })
})
