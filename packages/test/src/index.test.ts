import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { mkdtemp, readFile, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

import { IncompleteCaptureError, resolveTermaBinary, Terma } from "./index"
import { termaMatchers } from "./vitest"

const binaryPath = process.env.TERMA_TEST_BINARY ?? resolve(import.meta.dir, "../../../target/debug/terma")
let terminal: Terma

beforeAll(async () => {
  terminal = await Terma.make({ binaryPath })
})

afterAll(async () => {
  await terminal.close()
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
        "printf ready; IFS= read -r line; printf '\\r\\ngot:%s' \"$line\"; sleep 1",
      ],
      viewport: { cols: 20, rows: 4 },
    })

    await session.screen.waitForText("ready", { timeoutMs: 2_000 })
    await session.keyboard.type("hello")
    await session.keyboard.press("Enter")
    await session.screen.waitForText("got:hello", { timeoutMs: 2_000 })
    await session.resize({ cols: 30, rows: 5 })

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
      command: ["sh", "-c", "printf 'one\\r\\ntwo\\r\\nthree\\r\\nfour\\r\\nfive\\r\\n'; sleep 1"],
      viewport: { cols: 20, rows: 2 },
    })

    await session.screen.waitForText("five", { timeoutMs: 2_000 })

    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).not.toContain("one")
    expect(await session.logs.text()).toContain("one")
  })

  test("refuses to treat a deadline capture as stable by default", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "while :; do printf x; sleep 0.01; done"],
    })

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
    await using session = await terminal.launch({ command: ["sh", "-c", "exit 7"] })
    const result = await session.waitForExit({ timeoutMs: 2_000 })
    const status = await session.status()

    expect(result).toMatchObject({ reason: "exited", exit: { code: 7 } })
    expect(status.state).toBe("exited")
    expect(status.exit?.code).toBe(7)
  })

  test("accepts implemented control chords as typed key strings", async () => {
    await using session = await terminal.launch({
      command: [
        "sh",
        "-c",
        "stty -echo -icanon -isig; printf ready; byte=$(dd bs=1 count=1 2>/dev/null | od -An -tu1); printf ' key:%s' \"$byte\"; sleep 1",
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
      command: ["/bin/sh", "-c", "printf '%s:%s' \"${TERMA_PARENT_ONLY-unset}\" \"$VISIBLE\""],
      inheritEnv: false,
      env: { VISIBLE: "set" },
    })

    expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).toBe("unset:set")
  })

  test("waits for regular expressions and client predicates", async () => {
    await using session = await terminal.launch({
      command: ["sh", "-c", "printf 'saved 12 files'; sleep 1"],
    })

    await session.screen.waitForText(/saved \d+ files/, { timeoutMs: 2_000 })
    const snapshot = await session.screen.waitUntil((screen) => screen.text.endsWith("files"))
    expect(snapshot.text).toBe("saved 12 files")
  })

  test("records resized sessions and saves their timelines", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-recording-test-"))
    const path = join(directory, "resize.terma")
    await using session = await terminal.launch({
      command: ["sh", "-c", "printf ready; sleep 1"],
      record: true,
    })
    await session.screen.waitForText("ready", { timeoutMs: 2_000 })
    await session.resize({ cols: 100, rows: 32 })
    await session.saveRecording(path)

    const recording = await readFile(path, "utf8")
    expect(recording).toContain('"type":"resize"')
  })

  test("writes explicit failure artifacts with snapshot and recording evidence", async () => {
    const directory = await mkdtemp(join(tmpdir(), "terma-artifacts-test-"))
    await using reporting = await Terma.make({
      binaryPath,
      artifacts: { directory, includeTranscript: true, includeRecording: true },
    })
    await using session = await reporting.launch({
      command: ["sh", "-c", "printf evidence; sleep 1"],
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
  })

  test("drives an alternate-screen terminal workflow and snapshots its selected view", async () => {
    await using session = await terminal.launch({
      command: [
        "bash",
        "-c",
        "stty -echo -icanon; printf '\\033[?1049h\\033[2J\\033[HMenu\\r\\n> First\\r\\n  Second'; IFS= read -r -n 3 key; printf '\\033[2J\\033[HMenu\\r\\n  First\\r\\n> Second'; IFS= read -r -n 1 key; printf '\\033[2J\\033[HSelected: Second'; sleep 1",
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

  const { renderer, renderOnce } = await createTestRenderer({ width: 20, height: 5 })
  const makeSubmit = () => new BoxRenderable(renderer, {
    id: "submit", width: 10, height: 1, focusable: true,
  })
  let submit = makeSubmit()
  const hide = new BoxRenderable(renderer, {
    id: "hide", width: 10, height: 1, focusable: true,
  })
  renderer.root.add(submit)
  renderer.root.add(hide)
  renderer.root.add(new BoxRenderable(renderer, {
    id: "replace", width: 10, height: 1, focusable: true,
  }))
  await renderOnce()
  const provider = provideTerma(renderer, {
    application: { name: "client-semantic-test" },
    actions: {
      focus: true,
      activate: {
        submit: () => { Reflect.set(submit, "disabled", true) },
        hide: () => { submit.visible = false },
        replace: () => {
          submit.destroy()
          submit = makeSubmit()
          renderer.root.add(submit)
        },
      },
    },
  })
  if (!await provider.ready) throw new Error("semantic provider did not connect")
  process.stdout.write("semantic fixture ready\\n")
  await new Promise(() => {})
`

async function launchSemantic(client = terminal) {
  const session = await client.launch({
    command: [process.execPath, "--eval", semanticApplication],
    cwd: resolve(import.meta.dir, "../../opentui"),
    host: "opentui",
  })
  try {
    await session.semantic.waitFor("submit", "available", { timeoutMs: 2_000 })
    return session
  } catch (error) {
    await session.stop()
    throw error
  }
}

describe("semantic controls", () => {
  test("locators follow the ID across replacements unless an element guard pins the target", async () => {
    await using session = await launchSemantic()
    const submit = session.locator("submit")
    const { element } = await submit.waitFor("enabled")
    await session.locator("replace").click()
    await expect(submit.click({ element })).rejects.toMatchObject({ code: "REQUEST_FAILED" })
    await expect(termaMatchers.toHaveSemanticState(submit, "enabled", { element }))
      .rejects.toMatchObject({ code: "REQUEST_FAILED" })
    const current = await submit.assert("enabled")
    expect(current.element).not.toBe(element)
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
      await expect(session.semantic.assert("submit", "focused")).rejects.toMatchObject({
        name: "TermaError", code: "SEMANTIC_MISMATCH",
      })
    } finally {
      await rm(directory, { recursive: true, force: true })
    }
  })
})
