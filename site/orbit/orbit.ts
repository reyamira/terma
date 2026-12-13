import { readFile } from "node:fs/promises"
import {
  BoxRenderable,
  TextAttributes,
  TextRenderable,
  createCliRenderer,
  type BoxOptions,
  type KeyEvent,
} from "@opentui/core"
import { provideTerma } from "../../packages/opentui/src/index.ts"

type Theme = "Midnight" | "Dawn"
type Task = { id: string; title: string; detail: string; owner: string; priority: string; done: boolean }

const palettes = {
  Midnight: {
    background: "#101827", panel: "#172237", text: "#F2F5FF", muted: "#A2B3D0",
    border: "#344666", accent: "#99B4FF", selected: "#2D4469", success: "#8CE0BB", hot: "#FFB797",
  },
  Dawn: {
    background: "#FFF5DF", panel: "#F1E4C5", text: "#292C26", muted: "#70624D",
    border: "#B9A77E", accent: "#A63D28", selected: "#F3D08D", success: "#25674A", hot: "#A63D28",
  },
} satisfies Record<Theme, Record<string, string>>

// The file maps a visible choice to the palette that Apply actually installs.
// Read it once at launch so a repaired file takes effect on the next run.
async function readThemeMapping(): Promise<Record<Theme, Theme>> {
  let source: string
  try {
    source = await readFile("themes.json", "utf8")
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return { Midnight: "Midnight", Dawn: "Dawn" }
    throw error
  }
  const mapping: unknown = JSON.parse(source)
  if (
    typeof mapping !== "object" || mapping === null ||
    !("Midnight" in mapping) || !("Dawn" in mapping) ||
    !["Midnight", "Dawn"].includes(String(mapping.Midnight)) ||
    !["Midnight", "Dawn"].includes(String(mapping.Dawn))
  ) throw new Error("themes.json must map Midnight and Dawn to Midnight or Dawn")
  return mapping as Record<Theme, Theme>
}

const themeMapping = await readThemeMapping()
const projects = [
  {
    id: "launchpad", name: "Launchpad", category: "PRODUCT / RELEASE 0.8",
    tasks: [
      { id: "welcome", title: "Polish the welcome screen", detail: "Give new arrivals a clear first step.", owner: "Mira", priority: "HIGH", done: false },
      { id: "keys", title: "Review the keyboard map", detail: "Keep every action one keystroke away.", owner: "Ivo", priority: "MED", done: false },
      { id: "light", title: "Ship the light theme", detail: "A little daylight for the workspace.", owner: "Mira", priority: "HIGH", done: false },
      { id: "notes", title: "Write release notes", detail: "Tell the story behind the small details.", owner: "Sol", priority: "LOW", done: true },
    ] satisfies Task[],
  },
  {
    id: "fieldnotes", name: "Fieldnotes", category: "RESEARCH / NEXT UP",
    tasks: [
      { id: "interviews", title: "Collect interview notes", detail: "Bring the best observations together.", owner: "Sol", priority: "MED", done: false },
      { id: "patterns", title: "Find the common threads", detail: "Turn small signals into useful patterns.", owner: "Ivo", priority: "HIGH", done: false },
      { id: "sketch", title: "Sketch the next chapter", detail: "Make room for the next good idea.", owner: "Mira", priority: "LOW", done: true },
    ] satisfies Task[],
  },
]

let activeTheme: Theme = "Midnight"
let selectedTheme: Theme = "Midnight"
let applied = false
let view: "tasks" | "settings" = "tasks"
let projectIndex = 0
let taskIndex = 0
let focusId = "task-welcome"
let screen: BoxRenderable | undefined
let closing = false
const controls: string[] = []
const controlNodes = new Map<string, BoxRenderable>()
const activate: Record<string, () => void> = {}
const semantics: Record<string, { role: string; name: string }> = {}

const renderer = await createCliRenderer({
  exitOnCtrlC: false,
  screenMode: "alternate-screen",
  useMouse: true,
  useKittyKeyboard: null,
  targetFps: 30,
  consoleMode: "disabled",
  backgroundColor: palettes.Midnight.background,
})

function text(parent: BoxRenderable, content: string, options: Partial<ConstructorParameters<typeof TextRenderable>[1]> = {}) {
  const node = new TextRenderable(renderer, {
    content, height: 1, flexShrink: 0, fg: palettes[activeTheme].text,
    wrapMode: "none", truncate: true, selectable: false, ...options,
  })
  parent.add(node)
  return node
}

function box(parent: BoxRenderable, options: BoxOptions) {
  const node = new BoxRenderable(renderer, options)
  parent.add(node)
  return node
}

function button(parent: BoxRenderable, id: string, name: string, content: string, options: BoxOptions = {}, selected = false) {
  const palette = palettes[activeTheme]
  const background = selected ? palette.selected : palette.panel
  const node = box(parent, {
    id, height: 1, flexShrink: 0, focusable: true, backgroundColor: background,
    onMouseDown: () => { focusId = id; activate[id]?.() },
    ...options,
  })
  const label = text(node, content, {
    fg: selected ? palette.text : palette.accent, attributes: TextAttributes.BOLD,
    flexGrow: 1, flexShrink: 1, minWidth: 0,
  })
  semantics[id] = { role: "button", name }
  controls.push(id)
  controlNodes.set(id, node)
  node.on("focused", () => {
    focusId = id
    if (!options.border) label.fg = palette.text
    if (!options.border) node.backgroundColor = palette.selected
    renderer.requestRender()
  })
  node.on("blurred", () => {
    if (!options.border) label.fg = selected ? palette.text : palette.accent
    if (!options.border) node.backgroundColor = background
    renderer.requestRender()
  })
  return node
}

function openSettings() {
  view = "settings"
  selectedTheme = activeTheme
  applied = false
  focusId = selectedTheme.toLowerCase()
  render()
}

function openTasks() {
  view = "tasks"
  focusId = `task-${projects[projectIndex].tasks[taskIndex].id}`
  render()
}

function chooseTheme(theme: Theme) {
  selectedTheme = theme
  focusId = theme.toLowerCase()
  render()
}

function applyTheme() {
  activeTheme = themeMapping[selectedTheme]
  applied = true
  focusId = "apply"
  render()
}

activate.settings = openSettings
activate.tasks = openTasks
activate.midnight = () => chooseTheme("Midnight")
activate.dawn = () => chooseTheme("Dawn")
activate.apply = applyTheme
for (const [index, project] of projects.entries()) {
  activate[`project-${project.id}`] = () => {
    projectIndex = index
    taskIndex = 0
    openTasks()
  }
  for (const [index, task] of project.tasks.entries()) {
    activate[`task-${task.id}`] = () => {
      taskIndex = index
      task.done = !task.done
      focusId = `task-${task.id}`
      render()
    }
  }
}

function sidebar(parent: BoxRenderable) {
  const palette = palettes[activeTheme]
  const side = box(parent, {
    width: 14, height: "100%", flexShrink: 0, paddingTop: 1,
    border: ["right"], borderColor: palette.border, backgroundColor: palette.panel,
  })
  text(side, " WORKSPACE", { fg: palette.muted })
  text(side, " o Studio", { fg: palette.accent, attributes: TextAttributes.BOLD })
  text(side, "")
  text(side, " PROJECTS", { fg: palette.muted })
  for (const [index, project] of projects.entries()) {
    button(side, `project-${project.id}`, project.name, ` ${index === projectIndex ? ">" : " "} ${project.name}`,
      { width: "100%" }, view === "tasks" && index === projectIndex)
  }
  text(side, "")
  text(side, " PREFERENCES", { fg: palette.muted })
  button(side, "appearance", "Appearance", "   Appearance", { width: "100%" }, view === "settings")
  activate.appearance = openSettings
  box(side, { flexGrow: 1 })
  text(side, " LOCAL / 01", { fg: palette.muted })
  text(side, " All yours.", { fg: palette.muted })
  text(side, "")
}

function taskBoard(parent: BoxRenderable) {
  const palette = palettes[activeTheme]
  const project = projects[projectIndex]
  const completed = project.tasks.filter(task => task.done).length
  const main = box(parent, { flexGrow: 1, minWidth: 0, paddingX: 1, paddingTop: 1 })
  text(main, project.name, { fg: palette.accent, attributes: TextAttributes.BOLD })
  text(main, `Task board  /  ${project.tasks.length - completed} open  /  ${completed} done`, { fg: palette.muted })
  text(main, "")
  for (const [index, task] of project.tasks.entries()) {
    const selected = index === taskIndex
    const row = button(main, `task-${task.id}`, `${task.done ? "Reopen" : "Complete"} ${task.title}`,
      `${selected ? ">" : " "} [${task.done ? "x" : " "}] ${task.title}`,
      { width: "100%", flexDirection: "row" }, selected)
    // A separate right-hand label keeps the task readable as the pane grows.
    text(row, ` ${task.priority} `, { fg: task.done ? palette.success : palette.hot, width: 6, textAlign: "right" })
    if (index < project.tasks.length - 1) text(main, "")
  }
  box(main, { flexGrow: 1, minHeight: 0 })
  const task = project.tasks[taskIndex]
  text(main, `${project.category}  /  ${task.owner}`, { fg: palette.accent })
  text(main, task.detail, { fg: palette.muted })
}

function themeCard(parent: BoxRenderable, theme: Theme) {
  const preview = palettes[theme]
  const selected = selectedTheme === theme
  const card = button(parent, theme.toLowerCase(), theme, ` ${selected ? "(*)" : "( )"} ${theme}`,
    {
      height: 3, width: "100%", border: true, borderStyle: "rounded",
      focusedBorderColor: palettes[activeTheme].accent,
      borderColor: selected ? palettes[activeTheme].accent : palettes[activeTheme].border,
      backgroundColor: preview.background, flexDirection: "row", alignItems: "center",
    }, selected)
  const label = card.getChildren()[0] as TextRenderable
  label.fg = preview.text
  const swatches = box(card, { flexDirection: "row", height: 1, width: 11, flexShrink: 0, gap: 1 })
  for (const color of [preview.text, preview.accent, preview.success]) {
    text(swatches, "  ", { width: 2, bg: color })
  }
}

function settings(parent: BoxRenderable) {
  const palette = palettes[activeTheme]
  const main = box(parent, { flexGrow: 1, minWidth: 0, paddingX: 1, paddingTop: 1 })
  text(main, "Appearance", { fg: palette.accent, attributes: TextAttributes.BOLD })
  text(main, "A different light. The same workspace.", { fg: palette.muted })
  text(main, "")
  themeCard(main, "Midnight")
  themeCard(main, "Dawn")
  text(main, `Selected: ${selectedTheme}`, { fg: palette.muted })
  const status = `${applied ? "Applied" : "Current"}: ${activeTheme}`
  text(main, status, { id: "theme-status", fg: palette.success, attributes: TextAttributes.BOLD })
  semantics["theme-status"] = { role: "status", name: status }
  const actions = box(main, { height: 1, flexDirection: "row", gap: 2, marginTop: 1 })
  button(actions, "apply", "Apply", " Apply [Enter] ", { width: 15 }, true)
  button(actions, "tasks", "Tasks", " Tasks [t] ", { width: 11 })
}

function render() {
  const palette = palettes[activeTheme]
  if (screen) screen.destroyRecursively()
  controls.length = 0
  controlNodes.clear()
  for (const key of Object.keys(semantics)) delete semantics[key]
  renderer.setBackgroundColor(palette.background)
  screen = new BoxRenderable(renderer, {
    id: "orbit", width: "100%", height: "100%", flexDirection: "column",
    backgroundColor: palette.background, overflow: "hidden",
  })
  renderer.root.add(screen)
  const header = box(screen, {
    height: 3, flexShrink: 0, paddingX: 1,
    border: ["bottom"], borderColor: palette.border, backgroundColor: palette.panel,
  })
  const top = box(header, { height: 1, flexDirection: "row" })
  text(top, "Orbit / studio", { fg: palette.accent, attributes: TextAttributes.BOLD, flexGrow: 1 })
  text(top, `Theme: ${activeTheme}`, { fg: palette.text, width: 17 })
  button(top, "settings", "Settings", " Settings [s] ", { width: 14 })
  text(header, " A LITTLE SPACE FOR BIG IDEAS", { fg: palette.muted })
  const body = box(screen, { flexGrow: 1, minHeight: 0, flexDirection: "row", overflow: "hidden" })
  sidebar(body)
  if (view === "tasks") taskBoard(body)
  else settings(body)
  const footer = box(screen, {
    height: 2, flexShrink: 0, paddingX: 1, border: ["top"], borderColor: palette.border,
    backgroundColor: palette.panel,
  })
  text(footer, view === "tasks"
    ? "j/k move  Space toggle  Tab focus  s settings  q quit"
    : "Tab focus  m/d theme  Enter apply  t tasks  q quit", { fg: palette.muted })
  controlNodes.get(focusId)?.focus()
  renderer.requestRender()
}

function moveTask(delta: number) {
  const tasks = projects[projectIndex].tasks
  taskIndex = (taskIndex + delta + tasks.length) % tasks.length
  focusId = `task-${tasks[taskIndex].id}`
  render()
}

async function quit() {
  if (closing) return
  closing = true
  provider.close()
  renderer.destroy()
  await renderer.closed
}

function keypress(key: KeyEvent) {
  if (key.eventType === "release") return
  const name = key.name.toLowerCase()
  if (name === "q" || (key.ctrl && name === "c")) { void quit(); return }
  if (name === "tab") {
    const index = controls.indexOf(focusId)
    const next = (index + (key.shift ? -1 : 1) + controls.length) % controls.length
    controlNodes.get(controls[next])?.focus()
    return
  }
  if (name === "s") { openSettings(); return }
  if (name === "t" || (name === "escape" && view === "settings")) { openTasks(); return }
  if (view === "settings") {
    if (name === "d") chooseTheme("Dawn")
    else if (name === "m") chooseTheme("Midnight")
    else if (["up", "down", "left", "right", "j", "k"].includes(name)) chooseTheme(selectedTheme === "Dawn" ? "Midnight" : "Dawn")
    else if (name === "return" || name === "enter") {
      if (focusId === "midnight" || focusId === "dawn") applyTheme()
      else activate[focusId]?.()
    } else if (name === "space") activate[focusId]?.()
  } else {
    if (name === "down" || name === "j") moveTask(1)
    else if (name === "up" || name === "k") moveTask(-1)
    else if (name === "space") activate[focusId]?.()
    else if (name === "return" || name === "enter") activate[focusId]?.()
  }
}

render()
const provider = provideTerma(renderer, {
  application: { name: "Orbit", version: "0.8.0" },
  actions: { focus: true, activate },
  semantics,
})
renderer.keyInput.on("keypress", keypress)
renderer.once("destroy", () => renderer.keyInput.off("keypress", keypress))
