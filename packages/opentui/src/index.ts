import type { CliRenderer, Renderable } from "@opentui/core"
import { provideSemanticSnapshot, type Provider, type SemanticChange } from "./provider.js"

export type { Provider, SemanticChange } from "./provider.js"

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
  readonly element: number
  readonly focused: boolean
  readonly disabled: boolean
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

export function elements(renderer: CliRenderer): InteractableElement[] {
  return all(renderer.root)
    .flatMap((renderable) => {
      const bounds = visibleBounds(renderer, renderable)
      if (!bounds) return []
      return [
        {
          id: renderable.id,
          num: renderable.num,
          ...bounds,
          focusable: renderable.focusable,
          focused: renderable.focused,
          clickable: hasMouseListeners(renderable) && receivesClick(renderer, renderable),
          editor: renderer.currentFocusedEditor === renderable,
        },
      ]
    })
    .filter((element) => element.focusable || element.clickable || element.editor)
}

export function semanticSnapshot(renderer: CliRenderer): SemanticSnapshot {
  const renderables = new Map(all(renderer.root).map((renderable) => [renderable.num, renderable]))
  const ids = new Set<string>()
  return {
    format: "terma-semantic-snapshot-v1",
    nodes: elements(renderer).map((element) => {
      const preferred = element.id || `renderable-${element.num}`
      let id = preferred
      for (let suffix = element.num; ids.has(id); suffix++) id = `${preferred}-${suffix}`
      ids.add(id)
      const renderable = renderables.get(element.num)
      return {
        id,
        role: element.editor ? "textbox" : element.clickable ? "button" : "control",
        label: label(renderer, renderable, element),
        element: element.num,
        focused: element.focused || element.editor,
        disabled:
          renderable !== undefined &&
          (Reflect.get(renderable, "disabled") === true || Reflect.get(renderable, "enabled") === false),
      }
    }),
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
    readonly socketPath?: string
    readonly onError?: (error: unknown) => void
  },
): Provider {
  const provider = provideSemanticSnapshot({
    ...options,
    snapshot: async () => {
      renderer.requestRender()
      await renderer.idle()
      return semanticSnapshot(renderer)
    },
    observe(notify) {
      let previous: SemanticSnapshot | undefined
      let active = true
      let scheduled = false
      const afterRender = () => {
        if (scheduled) return
        scheduled = true
        // Hit testing must see the completed native frame, not its pending hit grid.
        queueMicrotask(() => {
          scheduled = false
          if (!active) return
          const current = semanticSnapshot(renderer)
          if (previous) notify(...snapshotChanges(previous, current))
          else notify("baseline")
          previous = current
        })
      }
      renderer.addPostProcessFn(afterRender)
      renderer.requestRender()
      return () => {
        active = false
        renderer.removePostProcessFn(afterRender)
      }
    },
  })
  const close = () => {
    renderer.off("destroy", close)
    provider.close()
  }
  renderer.once("destroy", close)
  return { ...provider, close }
}

function snapshotChanges(previous: SemanticSnapshot, current: SemanticSnapshot): SemanticChange[] {
  const before = new Map(previous.nodes.map((node) => [node.element, node]))
  const after = new Map(current.nodes.map((node) => [node.element, node]))
  const changes = new Set<SemanticChange>()
  for (const node of previous.nodes) {
    if (!after.has(node.element)) {
      changes.add("removed")
      if (node.focused) changes.add("blurred")
    }
  }
  for (const node of current.nodes) {
    const old = before.get(node.element)
    if (!old) {
      changes.add("added")
      if (node.focused) changes.add("focused")
      continue
    }
    if (node.focused !== old.focused) changes.add(node.focused ? "focused" : "blurred")
    if (node.disabled !== old.disabled) changes.add(node.disabled ? "disabled" : "enabled")
    if (node.id !== old.id || node.role !== old.role || node.label !== old.label) changes.add("updated")
  }
  if (
    changes.size === 0 &&
    previous.nodes.some((node, index) => node.element !== current.nodes[index]?.element)
  ) {
    changes.add("updated")
  }
  return [...changes]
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
