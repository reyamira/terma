import type { Frame, Run } from "../src/player/format.ts";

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
const css = (color: Color) => `#${[color.r, color.g, color.b].map((value) => value.toString(16).padStart(2, "0")).join("")}`;

// Export only composed cells. Do not publish the raw stream, input, or launch environment.
export function exportFrame(terminal: TerminalFrame, atMs: number): Frame {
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
