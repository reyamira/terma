import { createConnection, type Socket } from "node:net"

const semanticChanges = [
  "baseline",
  "added",
  "removed",
  "focused",
  "blurred",
  "enabled",
  "disabled",
  "updated",
  "completed",
  "opened",
] as const

export type SemanticChange = (typeof semanticChanges)[number]

export type SemanticAction = "focus" | "activate"

export type SemanticActionRequest = {
  readonly action: SemanticAction
  readonly control: string
  readonly element?: number
  readonly deadlineUnixMs: number
}

export type SemanticActionResult = {
  readonly action: SemanticAction
  readonly control: string
  readonly element: number
}

export function semanticError(code: string, message: string) {
  return Object.assign(new Error(message), { code })
}

export type Provider = {
  readonly enabled: boolean
  readonly ready: Promise<boolean>
  notify(change: Exclude<SemanticChange, "baseline">, control?: string): void
  close(): void
}

export function provideSemanticSnapshot(options: {
  readonly application: { readonly name: string; readonly version?: string }
  readonly snapshot: () => unknown | Promise<unknown>
  readonly action?: (
    request: SemanticActionRequest,
    assertCurrent: () => void,
  ) => SemanticActionResult | Promise<SemanticActionResult>
  readonly socketPath?: string
  readonly onError?: (error: unknown) => void
  readonly observe?: (
    notify: (...changes: SemanticChange[]) => void,
    notifyControl: (control: string, ...changes: Exclude<SemanticChange, "baseline">[]) => void,
  ) => () => void
}): Provider {
  if (!options.application.name) throw new TypeError("application.name is required")
  const socketPath = options.socketPath ?? process.env.TERMA_SEMANTIC_SOCKET
  if (!socketPath) return { enabled: false, ready: Promise.resolve(false), notify() {}, close() {} }
  const semanticSocketPath = socketPath

  let readySettled = false
  let connectedOnce = false
  let closed = false
  let socket: Socket | undefined
  // Keep the lock across reconnects until any dispatched callback has settled.
  let actionPending = false
  let reconnectTimer: ReturnType<typeof setTimeout> | undefined
  let reconnectDelay = 25
  let notify: (change: SemanticChange, control?: string) => void = () => {}
  let stopObservation = () => {}
  let resolveReady!: (value: boolean) => void
  const ready = new Promise<boolean>((resolve) => {
    resolveReady = resolve
  })
  const settleReady = (value: boolean) => {
    if (readySettled) return
    readySettled = true
    resolveReady(value)
  }
  connect()

  function connect() {
    let buffer = ""
    let protocolReady = false
    let watching = false
    let baselineEstablished = false
    let baselinePending = false
    let blocked = false
    let flushTask: NodeJS.Immediate | undefined
    let unobserve: (() => void) | undefined
    const pending = new Set<SemanticChange>()
    let controls = new Set<string>()
    const pendingControls = new Map<string, Set<Exclude<SemanticChange, "baseline">>>()
    const connection = createConnection(semanticSocketPath)
    socket = connection
    connection.setEncoding("utf8")
    notify = (change, control) => {
      if (!semanticChanges.includes(change)) throw new TypeError("Invalid semantic change")
      if (change === "baseline") throw new TypeError("The provider sends baseline automatically")
      report(change)
      if (control !== undefined) reportControl(control, change)
    }
    stopObservation = stopWatching
    connection.on("drain", () => {
      blocked = false
      scheduleFlush()
    })
    const handshakeTimer = setTimeout(
      () => fail(new Error("Terma semantic handshake timed out")),
      5_000,
    )
    handshakeTimer.unref()

    connection.once("connect", () =>
      send({
        type: "hello",
        protocolVersion: 1,
        application: options.application,
        capabilities: [
          "semantic.snapshot",
          "semantic.events",
          "semantic.controls",
          ...(options.action ? ["semantic.actions"] : []),
        ],
      }),
    )
    connection.on("data", (chunk) => {
      buffer += chunk
      const lines = buffer.split("\n")
      buffer = lines.pop() ?? ""
      for (const line of lines) {
        if (closed || connection.destroyed) return
        if (!line) return fail(new Error("Terma sent an empty semantic message"))
        try {
          receive(JSON.parse(line))
        } catch (error) {
          return fail(error)
        }
      }
    })
    connection.once("error", fail)
    connection.once("close", () => {
      clearTimeout(handshakeTimer)
      stopWatching()
      if (socket === connection) socket = undefined
      settleReady(false)
      if (!closed && connectedOnce) {
        reconnectTimer = setTimeout(connect, reconnectDelay)
        reconnectTimer.unref()
        reconnectDelay = Math.min(reconnectDelay * 2, 1_000)
      }
    })

    function receive(message: unknown) {
      if (!isRecord(message)) throw new Error("Terma sent an invalid semantic message")
      if (message.type === "ready" && message.protocolVersion === 1 && !protocolReady) {
        protocolReady = true
        connectedOnce = true
        reconnectDelay = 25
        clearTimeout(handshakeTimer)
        settleReady(true)
        return
      }
      if (message.type === "semantic.watch" && protocolReady && typeof message.enabled === "boolean") {
        if (!message.enabled) stopWatching()
        else {
          controls = watchControls(message.controls)
          for (const control of pendingControls.keys()) {
            if (!controls.has(control)) pendingControls.delete(control)
          }
          if (!watching) {
            watching = true
            if (options.observe) {
              const cleanup = options.observe(report, reportControl)
              if (watching && !closed && !connection.destroyed) unobserve = cleanup
              else cleanup()
            } else report("baseline")
          }
        }
        return
      }
      if (message.type === "semantic.action" && protocolReady) {
        if (!Number.isSafeInteger(message.id) || (message.id as number) < 0) {
          throw new Error("Terma sent an invalid semantic action request id")
        }
        const id = message.id as number
        let request: SemanticActionRequest
        try {
          request = actionRequest(message)
          if (!options.action) throw semanticError("ACTION_UNSUPPORTED", "Semantic actions are not enabled")
          assertCurrent()
          if (actionPending) throw semanticError("ACTION_BUSY", "A semantic action is still in progress")
        } catch (error) {
          sendError(id, error, "INVALID_REQUEST")
          return
        }
        actionPending = true
        Promise.resolve()
          .then(() => {
            assertCurrent()
            return options.action!(request, assertCurrent)
          })
          .then((value) => send({ type: "result", id, value }))
          .catch((error) => sendError(id, error, "ACTION_FAILED"))
          .finally(() => {
            actionPending = false
          })
        return

        function assertCurrent() {
          if (
            closed ||
            socket !== connection ||
            connection.destroyed ||
            connection.readableEnded ||
            connection.writableEnded
          ) {
            throw semanticError("CONNECTION_CLOSED", "The semantic action connection closed before dispatch")
          }
          if (Date.now() >= request.deadlineUnixMs) {
            throw semanticError("DEADLINE_EXCEEDED", "The semantic action deadline expired before dispatch")
          }
        }
      }
      if (message.type !== "semantic.snapshot" || !protocolReady || !Number.isSafeInteger(message.id)) {
        throw new Error("Terma sent an invalid semantic snapshot request")
      }
      const id = message.id as number
      Promise.resolve()
        .then(() => {
          if (closed || socket !== connection || connection.destroyed) return
          return options.snapshot()
        })
        .then((value) => send({ type: "result", id, value }))
        .catch((error) => sendError(id, error, "SNAPSHOT_FAILED"))
    }

    function sendError(id: number, error: unknown, fallback: string) {
      send({
        type: "error",
        id,
        error: {
          code: isRecord(error) && typeof error.code === "string" ? error.code : fallback,
          message: error instanceof Error ? error.message : String(error),
        },
      })
    }
    function report(...changes: SemanticChange[]) {
      if (!watching || connection.destroyed) return
      for (const change of changes) {
        if (!semanticChanges.includes(change)) throw new TypeError("Invalid semantic change")
        if (change === "baseline") {
          if (!baselineEstablished) baselinePending = true
          baselineEstablished = true
        } else pending.add(change)
      }
      scheduleFlush()
    }

    function reportControl(control: string, ...changes: Exclude<SemanticChange, "baseline">[]) {
      if (!watching || connection.destroyed || !controls.has(control) || changes.length === 0) return
      let pending = pendingControls.get(control)
      if (!pending) {
        pending = new Set()
        pendingControls.set(control, pending)
      }
      for (const change of changes) {
        if (!semanticChanges.includes(change) || (change as SemanticChange) === "baseline") {
          throw new TypeError("Invalid control semantic change")
        }
        pending.add(change)
      }
      scheduleFlush()
    }

    function scheduleFlush() {
      if (!watching || !baselineEstablished || blocked || flushTask || connection.destroyed) return
      if (!baselinePending && pending.size === 0 && pendingControls.size === 0) return
      flushTask = setImmediate(() => {
        flushTask = undefined
        if (baselinePending) {
          baselinePending = false
          blocked = !connection.write('{"type":"semantic.changed","changes":["baseline"]}\n')
        }
        if (!blocked && pending.size > 0) {
          const changes = [...pending]
          pending.clear()
          blocked = !connection.write(`${JSON.stringify({ type: "semantic.changed", changes })}\n`)
        }
        for (const [control, changes] of pendingControls) {
          if (blocked) break
          pendingControls.delete(control)
          blocked = !connection.write(
            `${JSON.stringify({ type: "semantic.changed", control, changes: [...changes] })}\n`,
          )
        }
      })
      flushTask.unref()
    }

    function stopWatching() {
      watching = false
      clearImmediate(flushTask)
      flushTask = undefined
      baselineEstablished = false
      baselinePending = false
      pending.clear()
      controls.clear()
      pendingControls.clear()
      const cleanup = unobserve
      unobserve = undefined
      cleanup?.()
    }

    function send(message: unknown) {
      if (!closed && socket === connection && !connection.destroyed && !connection.writableEnded) {
        connection.write(`${JSON.stringify(message)}\n`)
      }
    }

    function fail(error: unknown) {
      clearTimeout(handshakeTimer)
      stopWatching()
      if (!connectedOnce) settleReady(false)
      options.onError?.(error)
      connection.destroy()
    }
  }

  return {
    enabled: true,
    ready,
    notify(change, control) {
      notify(change, control)
    },
    close() {
      if (closed) return
      closed = true
      stopObservation()
      clearTimeout(reconnectTimer)
      settleReady(false)
      socket?.destroy()
    },
  }
}

function actionRequest(message: Record<string, unknown>): SemanticActionRequest {
  if (
    Object.keys(message).some(
      (key) => !["type", "id", "action", "control", "element", "deadlineUnixMs"].includes(key),
    ) ||
    (message.action !== "focus" && message.action !== "activate") ||
    typeof message.control !== "string" ||
    message.control.length === 0 ||
    Buffer.byteLength(message.control, "utf8") > 256 ||
    (Object.hasOwn(message, "element") &&
      (!Number.isSafeInteger(message.element) || (message.element as number) < 0)) ||
    !Number.isSafeInteger(message.deadlineUnixMs) ||
    (message.deadlineUnixMs as number) < 0
  ) {
    throw semanticError("INVALID_REQUEST", "Terma sent an invalid semantic action request")
  }
  return {
    action: message.action,
    control: message.control,
    ...(Object.hasOwn(message, "element") ? { element: message.element as number } : {}),
    deadlineUnixMs: message.deadlineUnixMs as number,
  }
}

function watchControls(value: unknown): Set<string> {
  if (value === undefined) return new Set()
  if (!Array.isArray(value) || value.length > 64) {
    throw new Error("Terma sent invalid semantic watch controls")
  }
  const controls = new Set<string>()
  for (const control of value) {
    if (
      typeof control !== "string" ||
      control.length === 0 ||
      Buffer.byteLength(control, "utf8") > 256 ||
      controls.has(control)
    ) {
      throw new Error("Terma sent invalid semantic watch controls")
    }
    controls.add(control)
  }
  return controls
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
}
