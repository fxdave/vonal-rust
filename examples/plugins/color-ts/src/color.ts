// A color picker for vonal: `color #3a8fd1` shows the color, which can be
// changed on the canvas, and copied as hex, rgb() or hsl().
//
// It has a command too: `vonalc color --format rgb teal` prints
// rgb(0, 128, 128), and `vonalc color` shows the picker and prints the
// color the user copies.
//
// The types of the imports come from ../../../wit/vonal.wit, generated into
// ./types by `npm run types`.

import * as client from "vonal:plugin/client@0.1.0";
import * as config from "vonal:plugin/config@0.1.0";
import * as host from "vonal:plugin/host@0.1.0";
import * as query from "vonal:plugin/query@0.1.0";
import * as ui from "vonal:plugin/ui@0.1.0";
import type * as Command from "vonal:plugin/command@0.1.0";
import type * as Plugin from "vonal:plugin/plugin@0.1.0";

type Color = ui.Color;
type Point = ui.Point;
type Shape = ui.Shape;
type CanvasInput = ui.CanvasInput;

/** Hue in degrees, saturation and value from 0 to 1 */
interface Hsv {
  h: number;
  s: number;
  v: number;
}

const FORMATS = ["Hex", "RGB", "HSL"];
const HEIGHT = 180;
const HUE_WIDTH = 28;
const SWATCH_WIDTH = 120;
const GAP = 12;
const CELLS_X = 36;
const CELLS_Y = 18;

const state = {
  prefix: "color ",
  color: { h: 210, s: 0.72, v: 0.82 } as Hsv,
  format: 0,
  /** what was typed after the prefix, the color is taken from it when it changes */
  typed: "",
  /** the part of the canvas which is dragged */
  dragging: undefined as "square" | "hue" | undefined,
  /** a `vonalc color` waits for the color the user copies */
  picking: false,
};

export const plugin: typeof Plugin = {
  configure() {
    const prefix = config.getOrCreate("prefix", { tag: "text", val: "color " });
    if (prefix.tag === "text") state.prefix = prefix.val;
    const format = config.getOrCreate("format", { tag: "text", val: "Hex" });
    if (format.tag === "text") state.format = Math.max(0, FORMATS.indexOf(format.val));
  },

  search() {
    const text = query.get();
    if (!text.startsWith(state.prefix)) return;
    query.breakFlow();

    const typed = text.slice(state.prefix.length).trim();
    if (typed !== state.typed) {
      state.typed = typed;
      const parsed = parse(typed);
      if (parsed) state.color = toHsv(parsed);
    }

    const rgb = toRgb(state.color);
    const names = typed && !parse(typed) ? namesStartingWith(typed) : [];
    if (names.length > 0) {
      ui.sectionTitle("Named colors");
      for (const name of names) {
        ui.row();
        ui.icon("color-select-symbolic,applications-graphics");
        if (ui.item(name, NAMES[name], "normal")) {
          query.set(state.prefix + name);
          query.moveCursorToEnd();
        }
      }
      return;
    }
    if (typed && !parse(typed)) {
      ui.passiveRow();
      ui.styledLabel(`"${typed}" isn't a color, try #3a8fd1, rgb(58, 143, 209) or a name like teal`, {
        color: { r: 255, g: 170, b: 120, a: 255 },
        monospace: false,
        strong: false,
        wrap: true,
      });
    }

    if (state.picking && !client.waiting()) state.picking = false;
    if (state.picking) {
      ui.passiveRow();
      ui.styledLabel("Copy a color to give it to vonalc", {
        color: { r: 255, g: 140, b: 90, a: 255 },
        monospace: false,
        strong: false,
        wrap: true,
      });
    }

    ui.passiveRow();
    picker();

    ui.row();
    ui.settingLabel("Format");
    const format = ui.select(FORMATS, state.format);
    if (format !== undefined) state.format = format;

    const formatted = formatColor(rgb, state.color, state.format);
    ui.row();
    if (ui.accentAction(`Copy ${formatted}`)) {
      host.copy(formatted);
      if (state.picking) {
        state.picking = false;
        client.reply({ stdout: formatted + "\n", stderr: "", exitCode: 0 });
      }
      host.hideWindow();
    }
    if (ui.secondaryAction("Put in the search bar")) {
      query.set(state.prefix + hex(rgb));
      query.moveCursorToEnd();
    }
  },
};

const USAGE = `Usage: vonalc color [--format hex|rgb|hsl] [COLOR ...]
Prints each COLOR, like #3a8fd1, rgb(58, 143, 209) or teal, in the format
(default: hex), a line each. With - as COLOR, the colors are read from stdin.
Without COLOR, it shows the picker, and prints the color the user copies.
Exit status: 0 done, 1 cancelled (the window was hidden), 2 error.
`;

function reply(exitCode: number, stdout: string, stderr = "") {
  client.reply({ stdout, stderr, exitCode });
}

function letUserPickAColor(format: number) {
  state.format = format;
  state.picking = true;
  query.set(state.prefix);
  query.moveCursorToEnd();
  host.showWindow();
}

export const command: typeof Command = {
  name() {
    return "color";
  },

  run(args: string[], stdin: string | undefined) {
    let format = state.format;
    const colors: string[] = [];
    for (let i = 0; i < args.length; i++) {
      const arg = args[i];
      if (arg === "--help" || arg === "-h") return reply(0, USAGE);
      if (arg === "--format") {
        const name = (args[++i] ?? "").toLowerCase();
        format = FORMATS.findIndex((f) => f.toLowerCase() === name);
        if (format < 0) return reply(2, "", `vonalc color: the format is hex, rgb or hsl\n`);
      } else if (arg === "-") {
        // vonal calls `run` again with it
        if (stdin === undefined) return client.askForStdin();
        colors.push(...stdin.split("\n").map((line) => line.trim()).filter((line) => line));
      } else {
        colors.push(arg);
      }
    }
    if (colors.length === 0 && !args.includes("-")) {
      return letUserPickAColor(format);
    }
    let out = "";
    for (const text of colors) {
      const rgb = parse(text);
      if (!rgb) return reply(2, out, `vonalc color: "${text}" isn't a color\n`);
      out += formatColor(rgb, toHsv(rgb), format) + "\n";
    }
    reply(0, out);
  },

  windowHidden() {
    if (state.picking) {
      state.picking = false;
      reply(1, "");
    }
  },
};

interface Layout {
  squareWidth: number;
  hueX: number;
  swatchX: number;
}

function picker() {
  const input = ui.canvas(0, HEIGHT);
  const squareWidth = Math.max(40, input.size.x - HUE_WIDTH - SWATCH_WIDTH - 2 * GAP);
  const hueX = squareWidth + GAP;
  const layout = { squareWidth, hueX, swatchX: hueX + HUE_WIDTH + GAP };
  changeColorWithPointer(input, layout);
  ui.draw([...squareAndHueStrip(layout), ...markersOfColor(layout), ...swatchWithValues(layout)]);
}

/** A drag stays in the part where it started */
function changeColorWithPointer(input: CanvasInput, { squareWidth, hueX }: Layout) {
  const at = input.hover;
  if (at && (input.dragStarted || input.clicked)) {
    state.dragging = at.x < squareWidth ? "square" : at.x >= hueX && at.x < hueX + HUE_WIDTH ? "hue" : undefined;
  }
  if (at && state.dragging && (input.dragging || input.clicked || input.dragStarted)) {
    if (state.dragging === "square") {
      state.color.s = clamp(at.x / squareWidth);
      state.color.v = 1 - clamp(at.y / HEIGHT);
    } else {
      state.color.h = clamp(at.y / HEIGHT) * 359.99;
    }
  }
  if (input.dragStopped || input.clicked) state.dragging = undefined;
  const isScrolled = input.scroll.y !== 0;
  if (at && isScrolled) {
    state.color.h = (state.color.h - input.scroll.y / 4 + 360) % 360;
  }
  if (input.doubleClicked) state.color = { h: 210, s: 0.72, v: 0.82 };
}

function squareAndHueStrip({ squareWidth, hueX }: Layout): Shape[] {
  const shapes: Shape[] = [];
  const cellW = squareWidth / CELLS_X;
  const cellH = HEIGHT / CELLS_Y;
  for (let i = 0; i < CELLS_X; i++) {
    for (let j = 0; j < CELLS_Y; j++) {
      const fill = toRgb({ h: state.color.h, s: (i + 0.5) / CELLS_X, v: 1 - (j + 0.5) / CELLS_Y });
      shapes.push(rect({ x: i * cellW, y: j * cellH }, { x: (i + 1) * cellW + 0.5, y: (j + 1) * cellH + 0.5 }, fill));
    }
  }
  const steps = 36;
  for (let i = 0; i < steps; i++) {
    const fill = toRgb({ h: (i / steps) * 360, s: 1, v: 1 });
    shapes.push(rect({ x: hueX, y: (i * HEIGHT) / steps }, { x: hueX + HUE_WIDTH, y: ((i + 1) * HEIGHT) / steps + 0.5 }, fill));
  }
  return shapes;
}

function markersOfColor({ squareWidth, hueX }: Layout): Shape[] {
  const shapes: Shape[] = [];
  const white = { r: 255, g: 255, b: 255, a: 255 };
  const black = { r: 0, g: 0, b: 0, a: 200 };
  const point = { x: state.color.s * squareWidth, y: (1 - state.color.v) * HEIGHT };
  shapes.push({ tag: "circle", val: { center: point, radius: 7, stroke: { width: 3, color: black } } });
  shapes.push({ tag: "circle", val: { center: point, radius: 7, stroke: { width: 1.5, color: white } } });
  const hueY = (state.color.h / 360) * HEIGHT;
  shapes.push({
    tag: "rect",
    val: { min: { x: hueX - 3, y: hueY - 3 }, max: { x: hueX + HUE_WIDTH + 3, y: hueY + 3 }, rounding: 2, stroke: { width: 2, color: white } },
  });
  return shapes;
}

function swatchWithValues({ swatchX }: Layout): Shape[] {
  const shapes: Shape[] = [];
  const rgb = toRgb(state.color);
  shapes.push({
    tag: "rect",
    val: { min: { x: swatchX, y: 0 }, max: { x: swatchX + SWATCH_WIDTH, y: HEIGHT - 48 }, rounding: 6, fill: rgb },
  });
  const textColor = { r: 220, g: 220, b: 220, a: 255 };
  [hex(rgb), `${rgb.r}, ${rgb.g}, ${rgb.b}`].forEach((text, i) => {
    shapes.push({
      tag: "text",
      val: { position: { x: swatchX + SWATCH_WIDTH / 2, y: HEIGHT - 36 + i * 20 }, anchor: "top", text, size: 14, color: textColor, monospace: true },
    });
  });
  return shapes;
}

function rect(min: Point, max: Point, fill: Color): Shape {
  return { tag: "rect", val: { min, max, rounding: 0, fill } };
}

function clamp(x: number): number {
  return Math.min(1, Math.max(0, x));
}

const NAMES: Record<string, string> = {
  black: "#000000", white: "#ffffff", red: "#ff0000", green: "#008000", blue: "#0000ff",
  yellow: "#ffff00", orange: "#ffa500", purple: "#800080", pink: "#ffc0cb", teal: "#008080",
  navy: "#000080", gray: "#808080", grey: "#808080", brown: "#a52a2a", gold: "#ffd700",
};

function namesStartingWith(text: string): string[] {
  return Object.keys(NAMES).filter((name) => name.startsWith(text.toLowerCase()));
}

/** A color from `#rgb`, `#rrggbb`, `rgb(r, g, b)` or a name */
function parse(text: string): Color | undefined {
  const t = NAMES[text.toLowerCase()] ?? text.toLowerCase();
  let m = /^#?([0-9a-f]{6})$/.exec(t);
  if (m) {
    const n = parseInt(m[1], 16);
    return { r: n >> 16, g: (n >> 8) & 255, b: n & 255, a: 255 };
  }
  m = /^#?([0-9a-f])([0-9a-f])([0-9a-f])$/.exec(t);
  if (m) {
    const [r, g, b] = [m[1], m[2], m[3]].map((c) => parseInt(c + c, 16));
    return { r, g, b, a: 255 };
  }
  m = /^rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)$/.exec(t);
  if (m) {
    const [r, g, b] = [m[1], m[2], m[3]].map((c) => Math.min(255, parseInt(c, 10)));
    return { r, g, b, a: 255 };
  }
  return undefined;
}

function toRgb({ h, s, v }: Hsv): Color {
  const f = (n: number) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return { r: f(5), g: f(3), b: f(1), a: 255 };
}

function toHsv({ r, g, b }: Color): Hsv {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B);
  const d = max - Math.min(R, G, B);
  let h = 0;
  if (d > 0) {
    if (max === R) h = 60 * (((G - B) / d + 6) % 6);
    else if (max === G) h = 60 * ((B - R) / d + 2);
    else h = 60 * ((R - G) / d + 4);
  }
  return { h, s: max === 0 ? 0 : d / max, v: max };
}

function hex({ r, g, b }: Color): string {
  return "#" + [r, g, b].map((c) => c.toString(16).padStart(2, "0")).join("");
}

function formatColor(rgb: Color, hsv: Hsv, format: number): string {
  switch (format) {
    case 1:
      return `rgb(${rgb.r}, ${rgb.g}, ${rgb.b})`;
    case 2: {
      const l = hsv.v * (1 - hsv.s / 2);
      const s = l === 0 || l === 1 ? 0 : (hsv.v - l) / Math.min(l, 1 - l);
      return `hsl(${Math.round(hsv.h)}, ${Math.round(s * 100)}%, ${Math.round(l * 100)}%)`;
    }
    default:
      return hex(rgb);
  }
}
