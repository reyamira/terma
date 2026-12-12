import { expect, spyOn, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { createServer, type Socket } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { BoxRenderable, InputRenderable, TextRenderable } from "@opentui/core"
import { createTestRenderer } from "@opentui/core/testing"
import { elements, provideTerma, semanticSnapshot } from "./index"
import { provideSemanticSnapshot } from "./provider"

test("discovers the same live interactable elements used by semantic snapshots", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit",
    width: 10,
    height: 3,
    onMouseDown: () => {},
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()

  expect(elements(setup.renderer)).toEqual([
    {
      id: "submit",
      num: button.num,
      x: 0,
      y: 0,
      width: 10,
      height: 3,
      focusable: false,
      focused: false,
      clickable: true,
      editor: false,
    },
  ])
  expect(semanticSnapshot(setup.renderer)).toEqual({
    format: "terma-semantic-snapshot-v1",
    nodes: [
      {
        id: "submit",
        role: "button",
        label: "submit",
        element: button.num,
        focused: false,
        disabled: false,
      },
    ],
  })
  setup.renderer.destroy()
})

test("omits controls hidden or clipped by their ancestors", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const hidden = new BoxRenderable(setup.renderer, { id: "hidden", visible: false })
  hidden.add(new BoxRenderable(setup.renderer, { id: "hidden-child", focusable: true, width: 5, height: 1 }))
  const clipped = new BoxRenderable(setup.renderer, { id: "clipped", overflow: "scroll", width: 5, height: 1 })
  clipped.add(
    new BoxRenderable(setup.renderer, {
      id: "clipped-child",
      focusable: true,
      position: "absolute",
      left: 10,
      width: 5,
      height: 1,
    }),
  )
  setup.renderer.root.add(hidden)
  setup.renderer.root.add(clipped)
  await setup.renderOnce()

  expect(semanticSnapshot(setup.renderer).nodes).toEqual([])
  setup.renderer.destroy()
})

test("excludes hidden descendants from labels and reports clipped geometry", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, { id: "button", focusable: true, width: 5, height: 1 })
  const secret = new BoxRenderable(setup.renderer, { visible: false, width: 5, height: 1 })
  Reflect.set(secret, "plainText", "secret")
  button.add(secret)
  const faded = new BoxRenderable(setup.renderer, { opacity: 0, width: 5, height: 1 })
  Reflect.set(faded, "plainText", "faded secret")
  button.add(faded)
  const clipped = new BoxRenderable(setup.renderer, { id: "clip", overflow: "hidden", width: 5, height: 1 })
  const partial = new BoxRenderable(setup.renderer, {
    id: "partial",
    focusable: true,
    position: "absolute",
    left: 4,
    width: 5,
    height: 1,
  })
  clipped.add(partial)
  setup.renderer.root.add(button)
  setup.renderer.root.add(clipped)
  await setup.renderOnce()

  expect(semanticSnapshot(setup.renderer).nodes.find((node) => node.id === "button")?.label).toBe("button")
  expect(elements(setup.renderer).find((element) => element.id === "partial")).toMatchObject({ x: 4, width: 1 })
  setup.renderer.destroy()
})

test("omits controls with zero effective opacity", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const transparent = new BoxRenderable(setup.renderer, {
    id: "transparent",
    focusable: true,
    opacity: 0,
    width: 5,
    height: 1,
  })
  const parent = new BoxRenderable(setup.renderer, { id: "transparent-parent", opacity: 0, width: 5, height: 1 })
  parent.add(new BoxRenderable(setup.renderer, { id: "transparent-child", focusable: true, width: 5, height: 1 }))
  setup.renderer.root.add(transparent)
  setup.renderer.root.add(parent)
  await setup.renderOnce()

  expect(semanticSnapshot(setup.renderer).nodes).toEqual([])
  setup.renderer.destroy()
})

test("keeps mouse controls reachable outside an occluded midpoint", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "wide-button",
    width: 10,
    height: 1,
    onMouseDown: () => {},
  })
  const overlay = new BoxRenderable(setup.renderer, {
    id: "overlay",
    position: "absolute",
    left: 4,
    width: 2,
    height: 1,
    zIndex: 1,
    onMouseDown: () => {},
  })
  setup.renderer.root.add(button)
  setup.renderer.root.add(overlay)
  await setup.renderOnce()

  expect(elements(setup.renderer).find((element) => element.id === "wide-button")?.clickable).toBe(true)
  setup.renderer.destroy()
})

test("keeps generated semantic node ids unique", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const first = new BoxRenderable(setup.renderer, { focusable: true, width: 1, height: 1 })
  const second = new BoxRenderable(setup.renderer, { focusable: true, width: 1, height: 1 })
  const third = new BoxRenderable(setup.renderer, { focusable: true, width: 1, height: 1 })
  first.id = `same-${third.num}`
  second.id = "same"
  third.id = "same"
  setup.renderer.root.add(first)
  setup.renderer.root.add(second)
  setup.renderer.root.add(third)
  await setup.renderOnce()

  const ids = semanticSnapshot(setup.renderer).nodes.map((node) => node.id)
  expect(new Set(ids).size).toBe(ids.length)
  setup.renderer.destroy()
})

test("exposes explicit nested scopes and names without adding container actions", async () => {
  const setup = await createTestRenderer({ width: 30, height: 10 })
  const profile = new BoxRenderable(setup.renderer, { id: "profile", width: 20, height: 6 })
  const settings = new BoxRenderable(setup.renderer, { id: "settings", width: 20, height: 4 })
  const wrapper = new BoxRenderable(setup.renderer, { width: 20, height: 2 })
  const save = new BoxRenderable(setup.renderer, { id: "save", focusable: true, width: 10, height: 1 })
  const input = new InputRenderable(setup.renderer, { id: "display-name", width: 10, value: "Private value" })
  wrapper.add(save)
  settings.add(wrapper)
  settings.add(input)
  profile.add(settings)
  setup.renderer.root.add(profile)
  await setup.renderOnce()
  const options = {
    semantics: {
      profile: { role: "dialog", name: "Profile" },
      settings: { role: "group", name: "Settings" },
      save: { role: "button", name: "Save Changes" },
      "display-name": { role: "textbox", name: "Display Name" },
    },
    actions: { focus: true, activate: { profile: () => {}, settings: () => {}, save: () => {} } },
  }
  try {
    expect(semanticSnapshot(setup.renderer, options).nodes).toEqual([
      { id: "profile", role: "dialog", label: "Profile", element: profile.num, focused: false, disabled: false, actions: [] },
      { id: "settings", role: "group", label: "Settings", parent: "profile", element: settings.num, focused: false, disabled: false, actions: [] },
      { id: "save", role: "button", label: "Save Changes", parent: "settings", element: save.num, focused: false, disabled: false, actions: ["focus", "activate"] },
      { id: "display-name", role: "textbox", label: "Display Name", parent: "settings", element: input.num, focused: false, disabled: false, actions: ["focus"] },
    ])
    expect(elements(setup.renderer).map((element) => element.id)).toEqual(["save", "display-name"])
    input.focus()
    await setup.renderOnce()
    expect(semanticSnapshot(setup.renderer, options).nodes.find((node) => node.id === "display-name")).toMatchObject({
      role: "textbox", label: "Display Name", parent: "settings", focused: true,
    })
  } finally {
    setup.renderer.destroy()
  }
})

test("keeps interactive IDs when metadata-only scopes have colliding IDs", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const scope = new BoxRenderable(setup.renderer, { id: "same", width: 10, height: 3 })
  const first = new BoxRenderable(setup.renderer, { id: "same", focusable: true, width: 5, height: 1 })
  const second = new BoxRenderable(setup.renderer, { id: "same", focusable: true, width: 5, height: 1 })
  scope.add(first)
  scope.add(second)
  setup.renderer.root.add(scope)
  await setup.renderOnce()
  try {
    const before = semanticSnapshot(setup.renderer).nodes
    const after = semanticSnapshot(setup.renderer, { semantics: { same: { role: "group", name: "Shared" } } }).nodes
    const scopeId = after.find((node) => node.element === scope.num)!.id
    expect(after.filter((node) => node.element !== scope.num).map((node) => node.id)).toEqual(before.map((node) => node.id))
    expect(new Set(after.map((node) => node.id)).size).toBe(3)
    expect(after.filter((node) => node.element !== scope.num).map((node) => node.parent)).toEqual([scopeId, scopeId])
  } finally {
    setup.renderer.destroy()
  }
})

test("uses only own semantic metadata entries including prototype-shaped IDs", async () => {
  const setup = await createTestRenderer({ width: 20, height: 8 })
  const inherited = new BoxRenderable(setup.renderer, { id: "inherited", width: 5, height: 1 })
  const own = new BoxRenderable(setup.renderer, { id: "own", width: 5, height: 1 })
  const prototype = new BoxRenderable(setup.renderer, { id: "__proto__", width: 5, height: 1 })
  const control = new BoxRenderable(setup.renderer, { id: "toString", focusable: true, width: 5, height: 1 })
  for (const renderable of [inherited, own, prototype, control]) setup.renderer.root.add(renderable)
  await setup.renderOnce()
  const semantics = Object.create(
    { inherited: { role: "dialog", name: "Not exposed" }, toString: { role: "button", name: "Not inherited" } },
    {
      own: { value: { name: "Own scope" } },
      ["__proto__"]: { value: { role: "group", name: "Prototype scope" } },
    },
  )
  try {
    expect(semanticSnapshot(setup.renderer, { semantics }).nodes.map(({ id, role, label }) => ({ id, role, label }))).toEqual([
      { id: "own", role: "control", label: "Own scope" },
      { id: "__proto__", role: "group", label: "Prototype scope" },
      { id: "toString", role: "control", label: "toString" },
    ])
  } finally {
    setup.renderer.destroy()
  }
})

test("omits hidden, transparent and clipped metadata scopes and their descendants", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const hidden = new BoxRenderable(setup.renderer, { id: "hidden", visible: false, width: 5, height: 1 })
  const faded = new BoxRenderable(setup.renderer, { id: "faded", opacity: 0, width: 5, height: 1 })
  const clipped = new BoxRenderable(setup.renderer, {
    id: "clipped", position: "absolute", left: 25, width: 5, height: 1,
  })
  for (const scope of [hidden, faded, clipped]) {
    scope.add(new BoxRenderable(setup.renderer, { id: `${scope.id}-child`, focusable: true, width: 5, height: 1 }))
    setup.renderer.root.add(scope)
  }
  await setup.renderOnce()
  try {
    expect(semanticSnapshot(setup.renderer, {
      semantics: {
        hidden: { role: "dialog", name: "Hidden" },
        faded: { role: "group", name: "Transparent" },
        clipped: { role: "group", name: "Outside" },
      },
    }).nodes).toEqual([])
  } finally {
    setup.renderer.destroy()
  }
})

test("provides semantic snapshots over the discovered Terma socket", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  setup.renderer.root.add(
    new BoxRenderable(setup.renderer, {
      id: "submit",
      width: 10,
      height: 3,
      onMouseDown: () => {},
    }),
  )
  await setup.renderOnce()
  const directory = await mkdtemp(join(tmpdir(), "terma-opentui-"))
  const socketPath = join(directory, "semantic.sock")
  let resolveResult!: (value: unknown) => void
  const result = new Promise((resolve) => {
    resolveResult = resolve
  })
  const server = createServer((socket) => {
    socket.setEncoding("utf8")
    let buffer = ""
    socket.on("data", (chunk) => {
      buffer += chunk
      const lines = buffer.split("\n")
      buffer = lines.pop() ?? ""
      for (const line of lines) {
        const message = JSON.parse(line)
        if (message.type === "hello") {
          expect(message.capabilities).toEqual(["semantic.snapshot", "semantic.events", "semantic.controls"])
          socket.write(`${JSON.stringify({ type: "ready", protocolVersion: 1 })}\n`)
          socket.write(`${JSON.stringify({ type: "semantic.snapshot", id: 1 })}\n`)
        }
        if (message.type === "result") resolveResult(message.value)
      }
    })
  })
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject)
    server.listen(socketPath, resolve)
  })
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture", version: "1.0.0" },
    socketPath,
  })

  try {
    expect(await provider.ready).toBe(true)
    expect(await result).toEqual(semanticSnapshot(setup.renderer))
  } finally {
    provider.close()
    setup.renderer.destroy()
    await new Promise<void>((resolve, reject) => server.close((error) => (error ? reject(error) : resolve())))
    await rm(directory, { recursive: true, force: true })
  }
})

test("reconnects after an established Terma connection closes", async () => {
  const directory = await mkdtemp(join(tmpdir(), "terma-opentui-reconnect-"))
  const socketPath = join(directory, "semantic.sock")
  let connections = 0
  let resolveResult!: (value: unknown) => void
  const result = new Promise((resolve) => {
    resolveResult = resolve
  })
  const server = createServer((socket) => {
    connections++
    const connection = connections
    socket.setEncoding("utf8")
    let buffer = ""
    socket.on("data", (chunk) => {
      buffer += chunk
      const lines = buffer.split("\n")
      buffer = lines.pop() ?? ""
      for (const line of lines) {
        const message = JSON.parse(line)
        if (message.type === "hello") {
          socket.write(`${JSON.stringify({ type: "ready", protocolVersion: 1 })}\n`)
          if (connection === 1) setTimeout(() => socket.destroy(), 10)
          else socket.write(`${JSON.stringify({ type: "semantic.snapshot", id: 2 })}\n`)
        }
        if (message.type === "result") resolveResult(message.value)
      }
    })
  })
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject)
    server.listen(socketPath, resolve)
  })
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath,
    snapshot: () => ({ format: "terma-semantic-snapshot-v1", nodes: [] }),
  })

  try {
    expect(await provider.ready).toBe(true)
    expect(
      await Promise.race([
        result,
        Bun.sleep(2_000).then(() => {
          throw new Error("provider did not reconnect")
        }),
      ]),
    ).toEqual({ format: "terma-semantic-snapshot-v1", nodes: [] })
    expect(connections).toBe(2)
  } finally {
    provider.close()
    await new Promise<void>((resolve, reject) => server.close((error) => (error ? reject(error) : resolve())))
    await rm(directory, { recursive: true, force: true })
  }
})

test("keeps retrying when the first reconnect attempt fails", async () => {
  const directory = await mkdtemp(join(tmpdir(), "terma-opentui-retry-"))
  const socketPath = join(directory, "semantic.sock")
  let firstSocket: import("node:net").Socket | undefined
  let resolveFailedRetry!: () => void
  const failedRetry = new Promise<void>((resolve) => {
    resolveFailedRetry = resolve
  })
  const firstServer = createServer((socket) => {
    firstSocket = socket
    socket.setEncoding("utf8")
    socket.once("data", () => socket.write(`${JSON.stringify({ type: "ready", protocolVersion: 1 })}\n`))
  })
  await new Promise<void>((resolve, reject) => {
    firstServer.once("error", reject)
    firstServer.listen(socketPath, resolve)
  })
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath,
    snapshot: () => ({ recovered: true }),
    onError: () => resolveFailedRetry(),
  })

  try {
    expect(await provider.ready).toBe(true)
    firstSocket?.destroy()
    await new Promise<void>((resolve, reject) => firstServer.close((error) => (error ? reject(error) : resolve())))
    await failedRetry

    let resolveResult!: (value: unknown) => void
    const result = new Promise((resolve) => {
      resolveResult = resolve
    })
    const secondServer = createServer((socket) => {
      socket.setEncoding("utf8")
      let buffer = ""
      socket.on("data", (chunk) => {
        buffer += chunk
        const lines = buffer.split("\n")
        buffer = lines.pop() ?? ""
        for (const line of lines) {
          const message = JSON.parse(line)
          if (message.type === "hello") {
            socket.write(`${JSON.stringify({ type: "ready", protocolVersion: 1 })}\n`)
            socket.write(`${JSON.stringify({ type: "semantic.snapshot", id: 3 })}\n`)
          }
          if (message.type === "result") resolveResult(message.value)
        }
      })
    })
    await new Promise<void>((resolve, reject) => {
      secondServer.once("error", reject)
      secondServer.listen(socketPath, resolve)
    })
    try {
      expect(
        await Promise.race([
          result,
          Bun.sleep(2_000).then(() => {
            throw new Error("provider stopped retrying")
          }),
        ]),
      ).toEqual({ recovered: true })
    } finally {
      provider.close()
      await new Promise<void>((resolve, reject) =>
        secondServer.close((error) => (error ? reject(error) : resolve())),
      )
    }
  } finally {
    provider.close()
    await rm(directory, { recursive: true, force: true })
  }
})

type ProviderMessage = {
  type: string
  changes?: string[]
  [key: string]: unknown
}

async function semanticHost() {
  const directory = await mkdtemp(join(tmpdir(), "terma-opentui-events-"))
  const socketPath = join(directory, "semantic.sock")
  const sockets = new Set<Socket>()
  const messages: ProviderMessage[] = []
  const waiting = new Map<string, (message: ProviderMessage) => void>()
  const replies = new Map<number, (message: ProviderMessage) => void>()
  let current: Socket | undefined
  let requestId = 0
  const server = createServer((socket) => {
    current = socket
    sockets.add(socket)
    socket.once("close", () => sockets.delete(socket))
    socket.setEncoding("utf8")
    let buffer = ""
    socket.on("data", (chunk) => {
      buffer += chunk
      const lines = buffer.split("\n")
      buffer = lines.pop() ?? ""
      for (const line of lines) {
        const message = JSON.parse(line) as ProviderMessage
        if (message.type === "result" || message.type === "error") {
          const reply = replies.get(message.id as number)
          if (reply) {
            replies.delete(message.id as number)
            reply(message)
            continue
          }
        }
        if (message.type === "hello") {
          socket.write('{"type":"ready","protocolVersion":1}\n')
        }
        const resolve = waiting.get(message.type)
        if (resolve) {
          waiting.delete(message.type)
          resolve(message)
        } else messages.push(message)
      }
    })
  })
  const listening = Promise.withResolvers<void>()
  server.once("error", listening.reject)
  server.listen(socketPath, listening.resolve)
  await listening.promise
  function send(...messages: unknown[]) {
    if (!current) throw new Error("Provider is not connected")
    current.write(messages.map((message) => JSON.stringify(message)).join("\n") + "\n")
  }
  function next(type: string): Promise<ProviderMessage> {
    const index = messages.findIndex((message) => message.type === type)
    if (index >= 0) return Promise.resolve(messages.splice(index, 1)[0]!)
    const { promise, resolve } = Promise.withResolvers<ProviderMessage>()
    waiting.set(type, resolve)
    return promise
  }
  function request(message: Record<string, unknown>) {
    const id = ++requestId
    const { promise, resolve } = Promise.withResolvers<ProviderMessage>()
    replies.set(id, resolve)
    send({ ...message, id })
    return promise
  }
  return {
    socketPath,
    next,
    send,
    request,
    action(action: string, control: unknown, options: Record<string, unknown> = {}) {
      return request({
        type: "semantic.action",
        action,
        control,
        deadlineUnixMs: Date.now() + 5_000,
        ...options,
      })
    },
    async watch(enabled: boolean, controls?: string[]) {
      send({ type: "semantic.watch", enabled, ...(controls === undefined ? {} : { controls }) })
      send({ type: "semantic.snapshot", id: ++requestId })
      await next("result")
    },
    disconnect() {
      current?.destroy()
    },
    async close() {
      for (const socket of sockets) socket.destroy()
      const closed = Promise.withResolvers<void>()
      server.close((error) => (error ? closed.reject(error) : closed.resolve()))
      await closed.promise
      await rm(directory, { recursive: true, force: true })
    },
  }
}

test("reports only semantic changes from rendered state and explicit application signals", async () => {
  const setup = await createTestRenderer({ width: 30, height: 8 })
  const button = new BoxRenderable(setup.renderer, {
    id: "private-control-id",
    width: 20,
    height: 2,
    focusable: true,
  })
  const text = new TextRenderable(setup.renderer, { content: "Private account label" })
  button.add(text)
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
  })
  const changed = (changes: string[]) => ({
    type: "semantic.changed",
    changes,
  })

  try {
    expect(await provider.ready).toBe(true)
    expect((await host.next("hello")).capabilities).toEqual(["semantic.snapshot", "semantic.events", "semantic.controls"])
    provider.notify("completed")
    await host.watch(true)
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))

    await setup.renderOnce()
    await setup.renderOnce()
    provider.notify("opened")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"]))

    text.content = "Another private label"
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"]))

    button.focus()
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["focused"]))
    button.blur()
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["blurred"]))

    Reflect.set(button, "disabled", true)
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["disabled"]))
    Reflect.set(button, "disabled", false)
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["enabled"]))

    const added = new BoxRenderable(setup.renderer, {
      id: "another-private-id",
      width: 10,
      height: 1,
      focusable: true,
    })
    setup.renderer.root.add(added)
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["added"]))
    added.visible = false
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["removed"]))

    for (let index = 0; index < 10_000; index++) {
      provider.notify("completed")
      provider.notify("opened")
    }
    expect(await host.next("semantic.changed")).toEqual(changed(["completed", "opened"]))
    expect(() => provider.notify("private text" as "completed")).toThrow(TypeError)
    expect(() => provider.notify("baseline" as "completed")).toThrow(TypeError)

    await host.watch(false)
    text.content = "Unobserved label"
    await setup.renderOnce()
    provider.notify("completed")
    await host.watch(true)
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))
    await host.watch(true)
    provider.notify("opened")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"]))

    host.disconnect()
    await host.next("hello")
    text.content = "Label after reconnect"
    await setup.renderOnce()
    provider.notify("completed")
    await host.watch(true)
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))
    setup.renderer.destroy()
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("publishes explicit role, name and nearest parent changes from fresh provider snapshots", async () => {
  const setup = await createTestRenderer({ width: 30, height: 8 })
  const profile = new BoxRenderable(setup.renderer, { id: "profile", width: 20, height: 5 })
  const group = new BoxRenderable(setup.renderer, { id: "group", width: 20, height: 3 })
  const save = new BoxRenderable(setup.renderer, { id: "save", focusable: true, width: 10, height: 1 })
  group.add(save)
  profile.add(group)
  setup.renderer.root.add(profile)
  await setup.renderOnce()
  const semantics: Record<string, { role?: string; name?: string }> = {
    profile: { role: "dialog", name: "Profile" },
    group: { role: "group", name: "Settings" },
    save: { role: "button", name: "Save Changes" },
  }
  const host = await semanticHost()
  let activations = 0
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    semantics,
    actions: { focus: true, activate: { profile: () => { activations++ }, save: () => { activations++ } } },
  })
  const changed = (changes: string[], control?: string) => ({
    type: "semantic.changed", changes, ...(control === undefined ? {} : { control }),
  })
  try {
    await provider.ready
    await host.watch(true, ["save"])
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))
    expect((await host.request({ type: "semantic.snapshot" })).value).toEqual(
      semanticSnapshot(setup.renderer, { semantics, actions: { focus: true, activate: { profile: () => {}, save: () => {} } } }),
    )
    expect(await host.action("activate", "profile")).toMatchObject({
      type: "error", error: { code: "ACTION_UNSUPPORTED" },
    })
    expect(activations).toBe(0)

    semantics.save!.role = "menuitem"
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"], "save"))

    semantics.save!.name = "Apply Changes"
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"], "save"))

    delete semantics.group
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["removed", "updated"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"], "save"))
    const snapshot = await host.request({ type: "semantic.snapshot" })
    expect(snapshot.value).toMatchObject({
      nodes: [
        { id: "profile", role: "dialog", label: "Profile" },
        { id: "save", role: "menuitem", label: "Apply Changes", parent: "profile", actions: ["focus", "activate"] },
      ],
    })
    expect(await host.action("activate", "save", { element: save.num })).toMatchObject({
      type: "result", value: { action: "activate", control: "save", element: save.num },
    })
    expect(activations).toBe(1)
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("removes render observation while unwatched, disconnected, and closed", async () => {
  const host = await semanticHost()
  let active = false
  let observations = 0
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath: host.socketPath,
    snapshot: () => ({ format: "terma-semantic-snapshot-v1", nodes: [] }),
    observe(notify) {
      active = true
      observations++
      notify("baseline")
      return () => {
        active = false
      }
    },
  })
  try {
    await provider.ready
    await host.next("hello")
    expect(active).toBe(false)
    await host.watch(true)
    expect(active).toBe(true)
    expect((await host.next("semantic.changed")).changes).toEqual(["baseline"])
    await host.watch(true)
    expect(observations).toBe(1)
    await host.watch(false)
    expect(active).toBe(false)
    await host.watch(true)
    expect((await host.next("semantic.changed")).changes).toEqual(["baseline"])
    host.disconnect()
    await host.next("hello")
    expect(active).toBe(false)
    await host.watch(true)
    expect((await host.next("semantic.changed")).changes).toEqual(["baseline"])
    provider.close()
    expect(active).toBe(false)
    expect(observations).toBe(3)
  } finally {
    provider.close()
    await host.close()
  }
})

test("disposes a watch closed during registration and cancels queued snapshots", async () => {
  const host = await semanticHost()
  const disposed = Promise.withResolvers<void>()
  let cleanups = 0
  let snapshots = 0
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath: host.socketPath,
    snapshot: () => {
      snapshots++
      return {}
    },
    observe(notify) {
      notify("baseline")
      provider.close()
      return () => {
        cleanups++
        provider.close()
        disposed.resolve()
      }
    },
  })
  try {
    await provider.ready
    host.send(
      { type: "semantic.snapshot", id: 100 },
      { type: "semantic.watch", enabled: true },
      { type: "semantic.watch", enabled: true },
    )
    await disposed.promise
    expect(cleanups).toBe(1)
    expect(snapshots).toBe(0)
  } finally {
    provider.close()
    await host.close()
  }
})

test("detaches watch cleanup before a cleanup callback closes the provider", async () => {
  const host = await semanticHost()
  const disposed = Promise.withResolvers<void>()
  let cleanups = 0
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath: host.socketPath,
    snapshot: () => ({}),
    observe(notify) {
      notify("baseline")
      return () => {
        cleanups++
        if (cleanups === 1) provider.close()
        disposed.resolve()
      }
    },
  })
  try {
    await provider.ready
    await host.watch(true)
    await host.next("semantic.changed")
    host.send({ type: "semantic.watch", enabled: false })
    await disposed.promise
    expect(cleanups).toBe(1)
  } finally {
    provider.close()
    await host.close()
  }
})

test("does not access the renderer after closure during snapshot and activation awaits", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const host = await semanticHost()
  const actionEntered = Promise.withResolvers<void>()
  const snapshotEntered = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const idle = setup.renderer.idle.bind(setup.renderer)
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions: {
      activate: {
        submit: async () => {
          actionEntered.resolve()
          await release.promise
        },
      },
    },
  })
  let restoreSpies = () => {}
  try {
    await provider.ready
    host.send({
      type: "semantic.action", id: 100, action: "activate", control: "submit",
      deadlineUnixMs: Date.now() + 5_000,
    })
    await actionEntered.promise
    setup.renderer.idle = async () => {
      snapshotEntered.resolve()
      await release.promise
    }
    host.send({ type: "semantic.snapshot", id: 101 })
    await snapshotEntered.promise
    provider.close()
    const render = spyOn(setup.renderer, "requestRender")
    const children = spyOn(setup.renderer.root, "getChildren")
    restoreSpies = () => {
      render.mockRestore()
      children.mockRestore()
    }
    release.resolve()
    const settled = Promise.withResolvers<void>()
    setImmediate(settled.resolve)
    await settled.promise
    expect(render).not.toHaveBeenCalled()
    expect(children).not.toHaveBeenCalled()
  } finally {
    release.resolve()
    restoreSpies()
    setup.renderer.idle = idle
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("projects rendered changes onto exact control ids without cross-control changes", async () => {
  const setup = await createTestRenderer({ width: 30, height: 8 })
  const first = new BoxRenderable(setup.renderer, {
    id: "duplicate",
    width: 20,
    height: 2,
    focusable: true,
  })
  const second = new BoxRenderable(setup.renderer, {
    id: "duplicate",
    width: 20,
    height: 2,
    focusable: true,
  })
  const firstText = new TextRenderable(setup.renderer, { content: "First label" })
  const secondText = new TextRenderable(setup.renderer, { content: "Second label" })
  first.add(firstText)
  second.add(secondText)
  setup.renderer.root.add(first)
  setup.renderer.root.add(second)
  await setup.renderOnce()
  const ids = semanticSnapshot(setup.renderer).nodes.map((node) => node.id)
  const firstId = ids[0]!
  const secondId = ids[1]!
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
  })
  const changed = (changes: string[], control?: string) => ({
    type: "semantic.changed",
    changes,
    ...(control === undefined ? {} : { control }),
  })
  try {
    await provider.ready
    await host.watch(true, [firstId, secondId])
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))

    firstText.content = "Changed first label"
    Reflect.set(second, "disabled", true)
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["updated", "disabled"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"], firstId))
    expect(await host.next("semantic.changed")).toEqual(changed(["disabled"], secondId))

    first.focus()
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["focused"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["focused"], firstId))
    second.focus()
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["blurred", "focused"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["blurred"], firstId))
    expect(await host.next("semantic.changed")).toEqual(changed(["focused"], secondId))

    second.visible = false
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["removed", "blurred"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["removed", "blurred"], secondId))
    second.visible = true
    await setup.renderOnce()
    const added = semanticSnapshot(setup.renderer).nodes.find((node) => node.element === second.num)!
    const addedChanges = added.focused ? ["added", "focused"] : ["added"]
    expect(await host.next("semantic.changed")).toEqual(changed(addedChanges))
    expect(await host.next("semantic.changed")).toEqual(changed(addedChanges, added.id))

    await host.watch(true, [secondId])
    firstText.content = "Only the global stream sees this"
    secondText.content = "Only the second control sees this"
    await setup.renderOnce()
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["updated"], secondId))
    provider.notify("completed")
    expect(await host.next("semantic.changed")).toEqual(changed(["completed"]))
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("replaces control interest without restarting observation and preserves old host messages", async () => {
  const host = await semanticHost()
  let observations = 0
  const provider = provideSemanticSnapshot({
    application: { name: "fixture" },
    socketPath: host.socketPath,
    snapshot: () => ({}),
    observe(notify) {
      observations++
      notify("baseline")
      return () => {}
    },
  })
  const changed = (changes: string[], control?: string) => ({
    type: "semantic.changed",
    changes,
    ...(control === undefined ? {} : { control }),
  })
  try {
    await provider.ready
    await host.watch(true)
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))
    provider.notify("opened", "dialog")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"]))

    await host.watch(true, ["dialog", "submit"])
    for (let index = 0; index < 1_000; index++) {
      provider.notify("opened", "dialog")
      provider.notify("completed", "submit")
      provider.notify("updated", "not-requested")
    }
    expect(await host.next("semantic.changed")).toEqual(changed(["opened", "completed", "updated"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"], "dialog"))
    expect(await host.next("semantic.changed")).toEqual(changed(["completed"], "submit"))

    await host.watch(true, ["submit"])
    provider.notify("opened", "dialog")
    provider.notify("completed", "submit")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened", "completed"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["completed"], "submit"))

    await host.watch(true)
    provider.notify("opened", "dialog")
    provider.notify("completed", "submit")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened", "completed"]))
    await host.watch(true, [])
    provider.notify("opened", "submit")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"]))
    expect(observations).toBe(1)

    await host.watch(false)
    provider.notify("completed", "submit")
    await host.watch(true, ["dialog"])
    expect(await host.next("semantic.changed")).toEqual(changed(["baseline"]))
    provider.notify("opened", "dialog")
    provider.notify("completed", "submit")
    expect(await host.next("semantic.changed")).toEqual(changed(["opened", "completed"]))
    expect(await host.next("semantic.changed")).toEqual(changed(["opened"], "dialog"))
    expect(observations).toBe(2)
  } finally {
    provider.close()
    await host.close()
  }
})

test("rejects malformed control interest before observing", async () => {
  const invalidControls = [
    null,
    "submit",
    [""],
    [1],
    ["submit", "submit"],
    ["é".repeat(129)],
    Array.from({ length: 65 }, (_, index) => `control-${index}`),
  ]
  for (const controls of invalidControls) {
    const host = await semanticHost()
    const failed = Promise.withResolvers<unknown>()
    let observations = 0
    const provider = provideSemanticSnapshot({
      application: { name: "fixture" },
      socketPath: host.socketPath,
      snapshot: () => ({}),
      onError: failed.resolve,
      observe(notify) {
        observations++
        notify("baseline")
        return () => {}
      },
    })
    try {
      await provider.ready
      host.send({ type: "semantic.watch", enabled: true, controls })
      expect(await failed.promise).toBeInstanceOf(Error)
      expect(observations).toBe(0)
    } finally {
      provider.close()
      await host.close()
    }
  }
})

test("advertises only reachable opted-in actions using exact current snapshot ids", async () => {
  const setup = await createTestRenderer({ width: 30, height: 10 })
  const firstGroup = new BoxRenderable(setup.renderer, { width: 20, height: 1 })
  const secondGroup = new BoxRenderable(setup.renderer, { width: 20, height: 1 })
  const first = new BoxRenderable(setup.renderer, { id: "same", width: 5, height: 1, focusable: true })
  const second = new BoxRenderable(setup.renderer, { id: "same", width: 5, height: 1, focusable: true })
  const inherited = new BoxRenderable(setup.renderer, { id: "toString", width: 5, height: 1, focusable: true })
  let clicks = 0
  const mouse = new BoxRenderable(setup.renderer, {
    id: "mouse",
    width: 5,
    height: 1,
    onMouseDown: () => { clicks++ },
  })
  const longId = new BoxRenderable(setup.renderer, {
    id: "é".repeat(129),
    width: 5,
    height: 1,
    focusable: true,
  })
  firstGroup.add(first)
  secondGroup.add(second)
  setup.renderer.root.add(firstGroup)
  setup.renderer.root.add(secondGroup)
  setup.renderer.root.add(inherited)
  setup.renderer.root.add(mouse)
  setup.renderer.root.add(longId)
  await setup.renderOnce()
  const secondId = semanticSnapshot(setup.renderer).nodes.find((node) => node.element === second.num)!.id
  expect(secondId).not.toBe("same")
  let activations = 0
  let inheritedActivations = 0
  const activate = Object.assign(
    Object.create({ same: () => { inheritedActivations++ } }),
    { [secondId]: () => { activations++ }, mouse: () => { activations++ } },
  )
  const actions = { focus: true, activate }
  const nodes = semanticSnapshot(setup.renderer, { actions }).nodes
  expect(nodes.find((node) => node.element === first.num)?.actions).toEqual(["focus"])
  expect(nodes.find((node) => node.element === second.num)?.actions).toEqual(["focus", "activate"])
  expect(nodes.find((node) => node.element === inherited.num)?.actions).toEqual(["focus"])
  expect(nodes.find((node) => node.element === mouse.num)?.actions).toEqual(["activate"])
  expect(nodes.find((node) => node.element === longId.num)?.actions).toEqual([])
  expect(semanticSnapshot(setup.renderer, { actions: { focus: false } }).nodes.every(
    (node) => node.actions?.length === 0,
  )).toBe(true)
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions,
  })
  try {
    await provider.ready
    expect((await host.next("hello")).capabilities).toEqual([
      "semantic.snapshot", "semantic.events", "semantic.controls", "semantic.actions",
    ])
    const snapshot = await host.request({ type: "semantic.snapshot" })
    expect(snapshot.value).toEqual(semanticSnapshot(setup.renderer, { actions }))
    expect(await host.action("focus", secondId, { element: second.num })).toMatchObject({
      type: "result",
      value: { action: "focus", control: secondId, element: second.num },
    })
    expect(second.focused).toBe(true)
    expect(first.focused).toBe(false)
    expect(await host.action("activate", secondId)).toMatchObject({ type: "result" })
    expect(await host.action("activate", "mouse")).toMatchObject({ type: "result" })
    expect(await host.action("activate", "same")).toMatchObject({
      type: "error", error: { code: "ACTION_UNSUPPORTED" },
    })
    expect(await host.action("activate", "toString")).toMatchObject({
      type: "error", error: { code: "ACTION_UNSUPPORTED" },
    })
    expect(await host.action("focus", "mouse")).toMatchObject({
      type: "error", error: { code: "ACTION_UNSUPPORTED" },
    })
    expect(await host.action("focus", secondId.toUpperCase())).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    expect(activations).toBe(2)
    expect(inheritedActivations).toBe(0)
    expect(clicks).toBe(0)
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("rejects malformed, stale, unavailable and unsupported actions without dispatch", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const group = new BoxRenderable(setup.renderer, { width: 10, height: 3, overflow: "hidden" })
  let activations = 0
  let clicks = 0
  const button = new BoxRenderable(setup.renderer, {
    id: "submit",
    width: 5,
    height: 1,
    focusable: true,
    onMouseDown: () => { clicks++ },
  })
  group.add(button)
  setup.renderer.root.add(group)
  await setup.renderOnce()
  const host = await semanticHost()
  const actions = { focus: true, activate: { submit: () => { activations++ } } }
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions,
  })
  try {
    await provider.ready
    for (const options of [
      { action: "click" },
      { control: "" },
      { control: "é".repeat(129) },
      { control: 42 },
      { element: -1 },
      { element: 0.5 },
      { element: Number.MAX_SAFE_INTEGER + 1 },
      { element: null },
      { deadlineUnixMs: undefined },
      { deadlineUnixMs: -1 },
      { deadlineUnixMs: 0.5 },
      { deadlineUnixMs: Number.MAX_SAFE_INTEGER + 1 },
      { unexpected: true },
    ]) {
      expect(await host.action("activate", "submit", options)).toMatchObject({
        type: "error", error: { code: "INVALID_REQUEST" },
      })
    }
    expect(await host.action("activate", "submit", { deadlineUnixMs: 0 })).toMatchObject({
      type: "error", error: { code: "DEADLINE_EXCEEDED" },
    })
    expect(await host.action("activate", "missing")).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    Reflect.set(button, "disabled", true)
    expect(await host.action("activate", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_DISABLED" },
    })
    expect(semanticSnapshot(setup.renderer, { actions }).nodes[0]?.actions).toEqual([])
    Reflect.set(button, "disabled", false)
    Reflect.set(group, "enabled", false)
    expect(semanticSnapshot(setup.renderer, { actions }).nodes[0]).toMatchObject({ disabled: true, actions: [] })
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_DISABLED" },
    })
    Reflect.set(group, "enabled", true)
    expect(semanticSnapshot(setup.renderer, { actions }).nodes[0]?.disabled).toBe(false)
    group.visible = false
    expect(await host.action("activate", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    group.visible = true
    button.visible = false
    expect(await host.action("activate", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    button.visible = true
    button.translateX = 20
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    button.translateX = 0
    const focus = button.focus
    button.focus = () => {}
    try {
      expect(await host.action("focus", "submit")).toMatchObject({
        type: "error", error: { code: "FOCUS_FAILED" },
      })
    } finally {
      button.focus = focus
    }
    expect(button.focused).toBe(false)
    button.destroy()
    expect(await host.action("activate", "submit")).toMatchObject({
      type: "error", error: { code: "CONTROL_NOT_FOUND" },
    })
    const replacement = new BoxRenderable(setup.renderer, {
      id: "submit", width: 5, height: 1, focusable: true,
    })
    group.add(replacement)
    expect(await host.action("activate", "submit", { element: button.num })).toMatchObject({
      type: "error", error: { code: "STALE_ELEMENT" },
    })
    expect(replacement.focused).toBe(false)
    expect(activations).toBe(0)
    expect(clicks).toBe(0)
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("completes async activation before replying and preserves watched focus and application events", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const entered = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions: {
      focus: true,
      activate: {
        submit: async () => {
          entered.resolve()
          await release.promise
          provider.notify("completed", "submit")
        },
      },
    },
  })
  try {
    await provider.ready
    await host.watch(true, ["submit"])
    expect((await host.next("semantic.changed")).changes).toEqual(["baseline"])
    expect(await host.action("focus", "submit")).toMatchObject({ type: "result" })
    expect(await host.next("semantic.changed")).toEqual({
      type: "semantic.changed", changes: ["focused"],
    })
    expect(await host.next("semantic.changed")).toEqual({
      type: "semantic.changed", control: "submit", changes: ["focused"],
    })
    let replied = false
    const result = host.action("activate", "submit").then((message) => {
      replied = true
      return message
    })
    await entered.promise
    expect(await host.request({ type: "semantic.snapshot" })).toMatchObject({ type: "result" })
    expect(replied).toBe(false)
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "ACTION_BUSY" },
    })
    release.resolve()
    expect(await result).toMatchObject({
      type: "result",
      value: { action: "activate", control: "submit", element: button.num },
    })
    expect(await host.next("semantic.changed")).toEqual({
      type: "semantic.changed", changes: ["completed"],
    })
    expect(await host.next("semantic.changed")).toEqual({
      type: "semantic.changed", control: "submit", changes: ["completed"],
    })
  } finally {
    release.resolve()
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("keeps dispatched async actions exclusive across reconnects without retrying", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  let activations = 0
  const entered = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const completed = Promise.withResolvers<void>()
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions: {
      focus: true,
      activate: {
        submit: async () => {
          activations++
          entered.resolve()
          await release.promise
          completed.resolve()
        },
      },
    },
  })
  try {
    await provider.ready
    await host.next("hello")
    host.send({
      type: "semantic.action", id: 100, action: "activate", control: "submit",
      deadlineUnixMs: Date.now() + 5_000,
    })
    await entered.promise
    host.disconnect()
    await host.next("hello")
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "ACTION_BUSY" },
    })
    release.resolve()
    await completed.promise
    await host.request({ type: "semantic.snapshot" })
    expect(await host.action("focus", "submit")).toMatchObject({ type: "result" })
    expect(button.focused).toBe(true)
    expect(activations).toBe(1)
  } finally {
    release.resolve()
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("rechecks the deadline after awaiting the renderer without dispatching", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const entered = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const idle = setup.renderer.idle.bind(setup.renderer)
  setup.renderer.idle = async () => {
    await idle()
    entered.resolve()
    await release.promise
  }
  let activations = 0
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions: { activate: { submit: () => { activations++ } } },
  })
  let restoreClock = () => {}
  try {
    await provider.ready
    const deadlineUnixMs = Date.now() + 5_000
    const result = host.action("activate", "submit", { deadlineUnixMs })
    await entered.promise
    const clock = spyOn(Date, "now").mockReturnValue(deadlineUnixMs)
    restoreClock = () => clock.mockRestore()
    release.resolve()
    expect(await result).toMatchObject({
      type: "error", error: { code: "DEADLINE_EXCEEDED" },
    })
    expect(activations).toBe(0)
    expect(button.focused).toBe(false)
  } finally {
    restoreClock()
    release.resolve()
    setup.renderer.idle = idle
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("does not dispatch after the connection closes during a renderer await", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const entered = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const idle = setup.renderer.idle.bind(setup.renderer)
  setup.renderer.idle = async () => {
    entered.resolve()
    await release.promise
    await idle()
  }
  let activations = 0
  const host = await semanticHost()
  const provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
    actions: { focus: true, activate: { submit: () => { activations++ } } },
  })
  try {
    await provider.ready
    await host.next("hello")
    host.send({
      type: "semantic.action", id: 100, action: "activate", control: "submit",
      deadlineUnixMs: Date.now() + 5_000,
    })
    await entered.promise
    host.disconnect()
    await host.next("hello")
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "ACTION_BUSY" },
    })
    release.resolve()
    await host.request({ type: "semantic.snapshot" })
    expect(activations).toBe(0)
    expect(button.focused).toBe(false)
    expect(await host.action("focus", "submit")).toMatchObject({ type: "result" })
    expect(button.focused).toBe(true)
  } finally {
    release.resolve()
    setup.renderer.idle = idle
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})

test("rejects unconfigured actions and releases the action lock after callback failure", async () => {
  const setup = await createTestRenderer({ width: 20, height: 5 })
  const button = new BoxRenderable(setup.renderer, {
    id: "submit", width: 5, height: 1, focusable: true,
  })
  setup.renderer.root.add(button)
  await setup.renderOnce()
  const host = await semanticHost()
  let provider = provideTerma(setup.renderer, {
    application: { name: "fixture" },
    socketPath: host.socketPath,
  })
  let activations = 0
  const failed = Promise.withResolvers<unknown>()
  try {
    await provider.ready
    expect((await host.next("hello")).capabilities).not.toContain("semantic.actions")
    expect(await host.action("focus", "submit")).toMatchObject({
      type: "error", error: { code: "ACTION_UNSUPPORTED" },
    })
    expect(button.focused).toBe(false)
    provider.close()
    provider = provideTerma(setup.renderer, {
      application: { name: "fixture" },
      socketPath: host.socketPath,
      onError: failed.resolve,
      actions: {
        focus: true,
        activate: {
          submit: async () => {
            activations++
            throw new Error("Activation rejected")
          },
        },
      },
    })
    await provider.ready
    await host.next("hello")
    expect(await host.action("activate", "submit")).toMatchObject({
      type: "error", error: { code: "ACTION_FAILED", message: "Activation rejected" },
    })
    expect(await host.action("focus", "submit")).toMatchObject({ type: "result" })
    expect(activations).toBe(1)
    host.send({
      type: "semantic.action", id: 0.5, action: "activate", control: "submit",
      deadlineUnixMs: Date.now() + 5_000,
    })
    expect(await failed.promise).toBeInstanceOf(Error)
    await host.next("hello")
    expect(activations).toBe(1)
  } finally {
    provider.close()
    setup.renderer.destroy()
    await host.close()
  }
})
