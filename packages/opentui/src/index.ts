import type { CliRenderer, Renderable } from "@opentui/core"
import {
  provideSemanticSnapshot,
  semanticError,
  type Provider,
  type SemanticAction,
  type SemanticActionRequest,
  type SemanticChange,
} from "./provider.js"

export type { Provider, SemanticAction, SemanticChange } from "./provider.js"

export type SemanticActions = {
  readonly focus?: boolean
  readonly activate?: Readonly<Record<string, () => void | Promise<void>>>
}

export type Semantics = Readonly<Record<string, {
  readonly role?: string
  readonly name?: string
}>>

export type InteractableElement = {
  readonly id: string
  readonly num: number
  readonly x: number
  readonly y: number
  readonly width: number
  readonly height: number
  readonly focusable: boolean
  readonly focused: boolean
  readonly clickable: boolean
  readonly editor: boolean
}

export type SemanticNode = {
  readonly id: string
  readonly role: string
  readonly label?: string
  readonly parent?: string
  readonly element: number
  readonly focused: boolean
  readonly disabled: boolean
  readonly actions?: readonly SemanticAction[]
}

export type SemanticSnapshot = {
  readonly format: "terma-semantic-snapshot-v1"
  readonly nodes: ReadonlyArray<SemanticNode>
}

function children(renderable: Renderable) {
  return renderable.getChildren().filter((child): child is Renderable => "num" in child)
}

function all(renderable: Renderable): Renderable[] {
  return [renderable, ...children(renderable).flatMap(all)]
}

function hasMouseListeners(renderable: Renderable) {
  const listener = Reflect.get(renderable, "_mouseListener")
  const listeners = Reflect.get(renderable, "_mouseListeners")
  return Boolean(listener) || (isRecord(listeners) && Object.keys(listeners).length > 0)
}

function receivesClick(renderer: CliRenderer, renderable: Renderable) {
  const bounds = visibleBounds(renderer, renderable)
  if (!bounds) return false
  const targets = new Set(all(renderable).map((item) => item.num))
  for (let y = Math.floor(bounds.y); y < Math.ceil(bounds.y + bounds.height); y++) {
    for (let x = Math.floor(bounds.x); x < Math.ceil(bounds.x + bounds.width); x++) {
      if (targets.has(renderer.hitTest(x, y))) return true
    }
  }
  return false
}

function liveElements(renderer: CliRenderer, semantics?: Semantics) {
  return all(renderer.root).flatMap((renderable) => {
    const bounds = visibleBounds(renderer, renderable)
    if (!bounds) return []
    const element: InteractableElement = {
      id: renderable.id,
      num: renderable.num,
      ...bounds,
      focusable: renderable.focusable,
      focused: renderable.focused,
      clickable: hasMouseListeners(renderable) && receivesClick(renderer, renderable),
      editor: renderer.currentFocusedEditor === renderable,
    }
    const interactive = element.focusable || element.clickable || element.editor
    const metadata = semantics && Object.hasOwn(semantics, renderable.id) ? semantics[renderable.id] : undefined
    return interactive || metadata !== undefined ? [{ renderable, element, interactive, metadata }] : []
  })
}

export function elements(renderer: CliRenderer): InteractableElement[] {
  return liveElements(renderer).map(({ element }) => element)
}

function disabled(renderable: Renderable) {
  for (let current: Renderable | null = renderable; current; current = current.parent) {
    if (Reflect.get(current, "disabled") === true || Reflect.get(current, "enabled") === false) return true
  }
  return false
}

function supportedActions(renderable: Renderable, id: string, actions: SemanticActions): SemanticAction[] {
  if (Buffer.byteLength(id, "utf8") > 256) return []
  const supported: SemanticAction[] = []
  if (actions.focus === true && renderable.focusable) supported.push("focus")
  if (
    actions.activate &&
    Object.hasOwn(actions.activate, id) &&
    typeof actions.activate[id] === "function"
  ) {
    supported.push("activate")
  }
  return supported
}

function semanticEntries(renderer: CliRenderer, options?: { readonly actions?: SemanticActions; readonly semantics?: Semantics }) {
  const entries = liveElements(renderer, options?.semantics)
  const ids = new Set<string>()
  const nodeIds = new Map<number, string>()
  // Metadata-only scopes must not change the IDs of existing interactive controls.
  for (const interactive of [true, false]) {
    for (const { element, interactive: isInteractive } of entries) {
      if (isInteractive !== interactive) continue
      const preferred = element.id || `renderable-${element.num}`
      let id = preferred
      for (let suffix = element.num; ids.has(id); suffix++) id = `${preferred}-${suffix}`
      ids.add(id)
      nodeIds.set(element.num, id)
    }
  }
  return entries.map(({ renderable, element, interactive, metadata }) => {
    const id = nodeIds.get(element.num)!
    let parent: string | undefined
    for (let ancestor = renderable.parent; ancestor; ancestor = ancestor.parent) {
      parent = nodeIds.get(ancestor.num)
      if (parent !== undefined) break
    }
    const isDisabled = disabled(renderable)
    const node: SemanticNode = {
      id,
      role: metadata?.role ?? (element.editor ? "textbox" : element.clickable ? "button" : "control"),
      label: metadata?.name ?? label(renderer, renderable, element),
      ...(parent === undefined ? {} : { parent }),
      element: element.num,
      focused: element.focused || element.editor,
      disabled: isDisabled,
      ...(options?.actions === undefined
        ? {}
        : { actions: isDisabled || !interactive ? [] : supportedActions(renderable, id, options.actions) }),
    }
    return { renderable, node }
  })
}

export function semanticSnapshot(
  renderer: CliRenderer,
  options?: { readonly actions?: SemanticActions; readonly semantics?: Semantics },
): SemanticSnapshot {
  return {
    format: "terma-semantic-snapshot-v1",
    nodes: semanticEntries(renderer, options).map(({ node }) => node),
  }
}

function visibleBounds(renderer: CliRenderer, renderable: Renderable) {
  if (
    renderable.isDestroyed ||
    !renderable.visible ||
    renderable.opacity <= 0 ||
    renderable.width <= 0 ||
    renderable.height <= 0
  ) {
    return undefined
  }
  let left = Math.max(0, renderable.screenX)
  let top = Math.max(0, renderable.screenY)
  let right = Math.min(renderer.width, renderable.screenX + renderable.width)
  let bottom = Math.min(renderer.height, renderable.screenY + renderable.height)
  for (let parent = renderable.parent; parent; parent = parent.parent) {
    if (parent.isDestroyed || !parent.visible || parent.opacity <= 0) return undefined
    if (parent.overflow !== "visible") {
      left = Math.max(left, parent.screenX)
      top = Math.max(top, parent.screenY)
      right = Math.min(right, parent.screenX + parent.width)
      bottom = Math.min(bottom, parent.screenY + parent.height)
    }
  }
  if (right <= left || bottom <= top) return undefined
  return { x: left, y: top, width: right - left, height: bottom - top }
}

export function provideTerma(
  renderer: CliRenderer,
  options: {
    readonly application: { readonly name: string; readonly version?: string }
    readonly actions?: SemanticActions
    readonly semantics?: Semantics
    readonly socketPath?: string
    readonly onError?: (error: unknown) => void
  },
): Provider {
  let closed = false
  const provider = provideSemanticSnapshot({
    ...options,
    snapshot: async () => {
      renderer.requestRender()
      await renderer.idle()
      if (closed) throw semanticError("CONNECTION_CLOSED", "The semantic provider closed during the snapshot")
      return semanticSnapshot(renderer, options)
    },
    ...(options.actions === undefined
      ? {}
      : {
          action: async (request: SemanticActionRequest, assertCurrent: () => void) => {
            assertCurrent()
            renderer.requestRender()
            await renderer.idle()
            assertCurrent()
            const entry = semanticEntries(renderer, options).find(
              ({ node }) => node.id === request.control,
            )
            if (!entry) throw semanticError("CONTROL_NOT_FOUND", "The semantic control is not present")
            const { renderable, node } = entry
            if (request.element !== undefined && request.element !== node.element) {
              throw semanticError("STALE_ELEMENT", "The semantic control has been replaced")
            }
            if (node.disabled) throw semanticError("CONTROL_DISABLED", "The semantic control is disabled")
            if (!node.actions?.includes(request.action)) {
              throw semanticError("ACTION_UNSUPPORTED", "The semantic control does not support this action")
            }
            assertCurrent()
            if (request.action === "focus") {
              renderable.focus()
              if (!renderable.focused || renderer.currentFocusedRenderable !== renderable) {
                throw semanticError("FOCUS_FAILED", "The semantic control did not receive focus")
              }
            } else {
              await options.actions!.activate![node.id]!()
            }
            if (!closed) renderer.requestRender()
            return { action: request.action, control: node.id, element: node.element }
          },
        }),
    observe(notify, notifyControl) {
      let previous: SemanticSnapshot | undefined
      let active = true
      let scheduled = false
      const afterRender = () => {
        if (scheduled) return
        scheduled = true
        // The frame event follows native presentation, including asynchronous output.
        queueMicrotask(() => {
          scheduled = false
          if (!active) return
          const current = semanticSnapshot(renderer, options)
          if (previous) snapshotChanges(previous, current, notify, notifyControl)
          else notify("baseline")
          previous = current
        })
      }
      renderer.on("frame", afterRender)
      renderer.requestRender()
      return () => {
        active = false
        renderer.off("frame", afterRender)
      }
    },
  })
  const close = () => {
    closed = true
    renderer.off("destroy", close)
    provider.close()
  }
  renderer.once("destroy", close)
  return { ...provider, close }
}

function snapshotChanges(
  previous: SemanticSnapshot,
  current: SemanticSnapshot,
  notify: (...changes: SemanticChange[]) => void,
  notifyControl: (control: string, ...changes: Exclude<SemanticChange, "baseline">[]) => void,
) {
  const before = new Map(previous.nodes.map((node) => [node.element, node]))
  const after = new Map(current.nodes.map((node) => [node.element, node]))
  const changes = new Set<SemanticChange>()
  function report(node: SemanticNode, change: Exclude<SemanticChange, "baseline">) {
    changes.add(change)
    notifyControl(node.id, change)
  }
  for (const node of previous.nodes) {
    if (!after.has(node.element)) {
      report(node, "removed")
      if (node.focused) report(node, "blurred")
    }
  }
  for (const node of current.nodes) {
    const old = before.get(node.element)
    if (!old) {
      report(node, "added")
      if (node.focused) report(node, "focused")
      continue
    }
    if (node.focused !== old.focused) report(node, node.focused ? "focused" : "blurred")
    if (node.disabled !== old.disabled) report(node, node.disabled ? "disabled" : "enabled")
    if (
      node.id !== old.id ||
      node.role !== old.role ||
      node.label !== old.label ||
      node.parent !== old.parent ||
      node.actions?.length !== old.actions?.length ||
      node.actions?.some((action, index) => action !== old.actions?.[index])
    ) {
      report(node, "updated")
    }
  }
  if (changes.size === 0) {
    for (const [index, node] of current.nodes.entries()) {
      if (node.element !== previous.nodes[index]?.element) report(node, "updated")
    }
  }
  notify(...changes)
}

function label(renderer: CliRenderer, renderable: Renderable | undefined, element: InteractableElement) {
  if (!renderable || element.editor) return element.id || undefined
  const text = all(renderable)
    .filter((item) => visibleBounds(renderer, item) !== undefined)
    .map((item) => Reflect.get(item, "plainText"))
    .find((value): value is string => typeof value === "string" && value.trim().length > 0)
  return text?.replaceAll(/\s+/g, " ").trim() || element.id || undefined
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value)
}
