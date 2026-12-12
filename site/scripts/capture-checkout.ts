// Run with: bun site/scripts/capture-checkout.ts [path/to/terma]
// Uses only Node APIs and the Terma CLI. Raw recordings stay in a private temporary directory.
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as hold } from "node:timers/promises";
import type { Frame, Replay, Run, Step } from "../src/player/format.ts";

type Color = { r: number; g: number; b: number };
type TerminalFrame = {
  cols: number;
  rows: number;
  foreground: Color;
  background: Color;
  cells: {
    x: number;
    y: number;
    text: string;
    width: number;
    foreground: Color;
    background: Color;
    attributes: { bold: boolean; italic: boolean; invisible: boolean; underline: string | null };
  }[];
};
type Marker = { type: "marker"; name: string; at_ms: number };

const scriptDirectory = dirname(fileURLToPath(import.meta.url));
const repository = resolve(scriptDirectory, "../..");
const terma = process.argv[2] ? resolve(process.argv[2]) : "terma";
const temporary = mkdtempSync(resolve(tmpdir(), "terma-demo-"));
const runtime = resolve(temporary, "runtime");
mkdirSync(runtime, { mode: 0o700 });
const recording = resolve(temporary, "checkout.terma");
const environment = {
  ...process.env,
  TERMA_RUNTIME_DIR: runtime,
  HOME: temporary,
  SHELL: "/bin/bash",
  PS1: "$ ",
  PROMPT_COMMAND: "",
  TERM: "xterm-256color",
  LC_ALL: "C.UTF-8",
};

function cli(...arguments_: string[]): string {
  const result = spawnSync(terma, arguments_, {
    cwd: temporary,
    env: environment,
    encoding: "utf8",
    timeout: 10_000,
    maxBuffer: 4 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    throw new Error(`terma ${arguments_.join(" ")}: ${result.error?.message ?? result.stderr}`);
  }
  return result.stdout;
}

const mark = (name: string) => cli("mark", "checkout", name);
const send = (pane: number, ...input: string[]) => cli("send", "checkout", "--pane", String(pane), ...input);
const wait = (pane: number, text: string) => cli("wait", "checkout", "--pane", String(pane), text);
const css = (color: Color) => `#${[color.r, color.g, color.b].map((value) => value.toString(16).padStart(2, "0")).join("")}`;

// Export the real composed cells, not pane output or a simulated terminal. Keep runs compact.
function exportFrame(terminal: TerminalFrame, atMs: number): Frame {
  const lines: Run[][] = Array.from({ length: terminal.rows }, () => []);
  const positions = new Uint16Array(terminal.rows);
  for (const cell of terminal.cells) {
    if (cell.y >= terminal.rows || cell.x >= terminal.cols || cell.width === 0) continue;
    const line = lines[cell.y]!;
    const gap = cell.x - positions[cell.y]!;
    if (gap > 0) line.push({ text: " ".repeat(gap) });
    const run: Run = { text: cell.attributes.invisible ? " ".repeat(cell.width) : cell.text || " " };
    if (css(cell.foreground) !== css(terminal.foreground)) run.fg = css(cell.foreground);
    if (css(cell.background) !== css(terminal.background)) run.bg = css(cell.background);
    if (cell.attributes.bold) run.bold = true;
    if (cell.attributes.italic) run.italic = true;
    if (cell.attributes.underline) run.underline = true;
    const previous = line.at(-1);
    if (previous && previous.fg === run.fg && previous.bg === run.bg && previous.bold === run.bold && previous.italic === run.italic && previous.underline === run.underline) {
      previous.text += run.text;
    } else {
      line.push(run);
    }
    positions[cell.y] = cell.x + cell.width;
  }
  for (const line of lines) {
    while (line.length) {
      const last = line.at(-1)!;
      if (last.bg) break;
      last.text = last.text.trimEnd();
      if (last.text) break;
      line.pop();
    }
  }
  return { atMs, lines };
}

writeFileSync(resolve(temporary, "checkout.mjs"), `export function total() {
  const price = 25;
  const qty = 2;
  const discount = 10;
  return price * qty + discount;
}
`);
writeFileSync(resolve(temporary, "checkout.test.mjs"), `import assert from 'node:assert/strict';
import { total } from './checkout.mjs';
const actual = total();
try {
  assert.equal(actual, 40);
  console.log('\\x1b[32mPASS checkout total\\x1b[0m');
  console.log('  2 x $25, less $10');
  console.log('  total $' + actual);
} catch (error) {
  if (!(error instanceof assert.AssertionError)) throw error;
  console.log('\\x1b[31mFAIL checkout total\\x1b[0m');
  console.log('  2 x $25, less $10');
  console.log('  expected $40');
  console.log('  received $' + actual);
  process.exitCode = 1;
}
`);

try {
  // A direct Terma PTY supplies the real terminal for the foreground workspace.
  cli("start", "capture-host", "--cols", "80", "--rows", "18", "--", terma,
    "run", "checkout", "--cwd", temporary, "--tab-position", "top", "--record", recording,
    "--", "vim", "-Nu", "NONE", "-n", "-i", "NONE", "-N",
    "-c", "set laststatus=2 statusline=%f%m nowrap noruler noshowmode",
    "-c", "syntax on", "checkout.mjs");
  cli("wait", "capture-host", "return price");
  cli("layout", "checkout", "--grid", "2x1", "--", "/bin/bash", "--noprofile", "--norc", "-i");
  const panes = JSON.parse(cli("panes", "checkout", "--json")) as { id: number }[];
  const editor = panes[0]!.id;
  const test = panes[1]!.id;
  wait(test, "$");
  cli("focus", "checkout", "--pane", String(test));
  mark("workspace");
  await hold(2_000);

  mark("failure");
  cli("send", "checkout", "--pane", String(test), "--pace-ms", "32", "text:node checkout.test.mjs", "enter");
  wait(test, "received $60");
  mark("failed");
  await hold(2_400);

  mark("edit");
  cli("focus", "checkout", "--pane", String(editor));
  send(editor, "text:5G");
  cli("send", "checkout", "--pane", String(editor), "--pace-ms", "85", "text::s/+/-/", "enter");
  wait(editor, "return price * qty - discount;");
  mark("modified");
  await hold(2_400);

  mark("detach");
  cli("send", "capture-host", "ctrl-b", "text:d");
  // This read succeeds after the human terminal detached. Both pane processes stay alive.
  wait(editor, "checkout.mjs[+]");
  await hold(1_800);
  cli("start", "return-host", "--cols", "80", "--rows", "18", "--", terma, "attach", "checkout");
  cli("wait", "return-host", "return price * qty - discount;");
  mark("returned");
  await hold(1_000);

  mark("verify");
  send(editor, "text::w", "enter");
  wait(editor, "written");
  cli("focus", "checkout", "--pane", String(test));
  cli("send", "checkout", "--pane", String(test), "--pace-ms", "32", "text:node checkout.test.mjs", "enter");
  wait(test, "PASS checkout total");
  mark("passed");
  await hold(4_000);
  mark("end");

  const entries = readFileSync(recording, "utf8").trim().split("\n").map((line) => JSON.parse(line));
  const markers = new Map<string, number>(entries.filter((entry): entry is Marker => entry.type === "marker").map((entry) => [entry.name, entry.at_ms]));
  const moment = (name: string) => {
    const at = markers.get(name);
    if (at === undefined) throw new Error(`Missing recording marker: ${name}`);
    return at;
  };
  const start = moment("workspace");
  const end = moment("end");
  const steps: Step[] = [
    { atMs: 0, title: "Two panes", detail: "Keep Vim open in the first pane. Add a shell beside it for the checkout test.", command: "terma layout checkout --grid 2x1 -- /bin/bash --noprofile --norc -i" },
    { atMs: moment("failed") - start, title: "Find the failure", detail: "The test expects $40. Adding the discount instead of subtracting it produces $60.", command: `terma send checkout --pane ${test} 'text:node checkout.test.mjs' enter` },
    { atMs: moment("modified") - start, title: "Edit in Vim", detail: "Subtract the discount. The [+] next to checkout.mjs marks an unsaved edit.", command: `terma send checkout --pane ${editor} text:5G text::s/+/-/ enter` },
    { atMs: moment("detach") - start, title: "Reattach", detail: "Detach with Ctrl+B, then d. Reattach to the same unsaved buffer and test output.", command: "terma attach checkout" },
    { atMs: moment("passed") - start, title: "Verify the fix", detail: "After saving, the same test passes. The last run shows the correct total of $40.", command: `terma interact checkout --pane ${editor} text::w enter --wait-for written && terma send checkout --pane ${test} 'text:node checkout.test.mjs' enter` },
  ];
  const samples = new Set<number>([start, end, ...markers.values()].filter((at) => at >= start && at <= end));
  // Sample output changes only. Presentation holds need no repeated replay subprocesses.
  let lastSample = start;
  for (const entry of entries) {
    if (entry.type === "output" && entry.at_ms >= start && entry.at_ms <= end && entry.at_ms - lastSample >= 180) {
      samples.add(entry.at_ms);
      lastSample = entry.at_ms;
    }
  }
  const frames: Frame[] = [];
  let previous = "";
  for (const at of [...samples].sort((a, b) => a - b)) {
    const terminal = JSON.parse(cli("show", "--recording", recording, "--at-ms", String(at), "--format", "json")) as TerminalFrame;
    if (terminal.cols !== 80 || terminal.rows !== 18) throw new Error("Unexpected composed workspace geometry");
    const frame = exportFrame(terminal, at - start);
    const content = JSON.stringify(frame.lines);
    if (content !== previous) {
      frames.push(frame);
      previous = content;
    }
  }
  const replay: Replay = { version: 1, cols: 80, rows: 18, durationMs: end - start, frames, steps };
  const output = resolve(repository, "site/public/replays/checkout.json");
  mkdirSync(dirname(output), { recursive: true });
  writeFileSync(output, JSON.stringify(replay));
  console.log(`Exported ${frames.length} real composed frames, ${replay.durationMs} ms, ${steps.length} chapters.`);
} catch (error) {
  const screen = spawnSync(terma, ["show", "checkout"], { env: environment, encoding: "utf8", timeout: 5_000 });
  console.error(screen.stdout);
  throw error;
} finally {
  // Stop only sessions created inside this private runtime, including partial launches.
  for (const name of ["checkout", "capture-host", "return-host"]) {
    spawnSync(terma, ["stop", name], { env: environment, encoding: "utf8", timeout: 5_000 });
  }
  rmSync(temporary, { recursive: true, force: true });
}
