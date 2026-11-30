const SYNTAX = /[A-Za-z]|[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/gu;
const ARITY = { M: 2, L: 2, H: 1, V: 1, T: 2, Q: 4, S: 4, C: 6, A: 7, Z: 0 };
const isCommand = (token) => /^[A-Za-z]$/u.test(token);
export const number = (value) => Math.round((Number(value) || 0) * 1000) / 1000;

// libvisio emits absolute SVG geometry. Resolve the shorthand commands so
// the same path can be edited as a self-contained diagrams.net stencil.
export function readPath(value) {
  const tokens = value?.match(SYNTAX) ?? [];
  if (tokens.length > 25_000) throw new Error("A Visio shape exceeds the editable geometry limit.");
  const commands = [];
  let previous = [0, 0];
  let origin = previous;
  let control = null;
  for (let index = 0; index < tokens.length;) {
    const kind = tokens[index++];
    const length = ARITY[kind];
    const values = tokens.slice(index, index + length).map(Number);
    if (length === undefined || values.length !== length || !values.every(Number.isFinite)
      || (index < tokens.length && !length && !isCommand(tokens[index]))) return null;
    index += length;
    const [x, y] = previous;
    const last = commands.at(-1)?.kind;
    let command = kind;
    let points = values;
    if (kind === "H" || kind === "V") {
      command = "L";
      points = kind === "H" ? [values[0], y] : [x, values[0]];
    }
    if (kind === "S" || kind === "T") {
      command = kind === "S" ? "C" : "Q";
      const reflection = last === command && control ? [2 * x - control[0], 2 * y - control[1]] : previous;
      points = [...reflection, ...values];
    }
    if (!commands.length && command !== "M") return null;
    if (command === "A" && (![0, 1].includes(points[3]) || ![0, 1].includes(points[4]))) return null;
    if (command === "M") origin = points;
    previous = command === "Z" ? origin : points.slice(-2);
    control = ["C", "Q"].includes(command) ? points.slice(-4, -2) : null;
    commands.push({ kind: command, points });
  }
  return commands.length > 1 ? commands : null;
}

export function bounds(points) {
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  for (const [x, y] of points) {
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, x);
    bottom = Math.max(bottom, y);
  }
  return { x: left, y: top, width: right - left, height: bottom - top };
}

export function pathBounds(commands) {
  const points = [];
  for (const { kind, points: values } of commands) {
    if (kind === "A") {
      const [rx, ry, , , , x, y] = values;
      points.push([x, y]);
      // Keep the full extent when libvisio emits an elliptical arc.
      const [fromX, fromY] = points.at(-2);
      const limit = Math.max(rx, ry);
      points.push([Math.min(x, fromX) - limit, Math.min(y, fromY) - limit],
        [Math.max(x, fromX) + limit, Math.max(y, fromY) + limit], [x, y]);
    } else {
      for (let i = 0; i < values.length; i += 2) points.push(values.slice(i, i + 2));
    }
  }
  return bounds(points);
}

export function rectPath(x, y, width, height) {
  return [{ kind: "M", points: [x, y] }, { kind: "L", points: [x + width, y] },
    { kind: "L", points: [x + width, y + height] }, { kind: "L", points: [x, y + height] },
    { kind: "Z", points: [] }];
}

export function isRectangle(commands, box) {
  const points = commands.filter(({ kind }) => kind !== "Z").map(({ points }) => points);
  if (points.length === 5 && points[0].every((value, index) => value === points[4][index])) points.pop();
  if (points.length !== 4 || !commands.every(({ kind }) => ["M", "L", "Z"].includes(kind))
    || !commands.some(({ kind }) => kind === "Z") || !box.width || !box.height) return false;
  const { x, y, width, height } = box;
  return new Set(points.map(([px, py]) => `${px}/${py}`)).size === 4 && points.every(([px, py]) =>
    [x, x + width].some((vertex) => Math.abs(vertex - px) < 0.001) &&
    [y, y + height].some((vertex) => Math.abs(vertex - py) < 0.001));
}

export function stencilPath(commands, box) {
  const x = (value) => number(value - box.x);
  const y = (value) => number(value - box.y);
  return commands.map(({ kind, points }) => {
    const [a, b, c, d, e, f, g] = points;
    switch (kind) {
      case "M": return `<move x="${x(a)}" y="${y(b)}"/>`;
      case "L": return `<line x="${x(a)}" y="${y(b)}"/>`;
      case "Q": return `<quad x1="${x(a)}" y1="${y(b)}" x2="${x(c)}" y2="${y(d)}"/>`;
      case "C": return `<curve x1="${x(a)}" y1="${y(b)}" x2="${x(c)}" y2="${y(d)}" x3="${x(e)}" y3="${y(f)}"/>`;
      case "A": return `<arc rx="${number(a)}" ry="${number(b)}" x-axis-rotation="${number(c)}" large-arc-flag="${d}" sweep-flag="${e}" x="${x(f)}" y="${y(g)}"/>`;
      case "Z": return "<close/>";
    }
  }).join("");
}

export function unionBox(items) {
  return bounds(items.flatMap(({ box: { x, y, width, height } }) => [[x, y], [x + width, y + height]]));
}

const midpoint = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
const length = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);

// draw.io edges expose movable waypoints. Subdivide source Bézier segments
// until their extra length over the chord is below a fraction of a point.
export function connectorPoints(commands, remember) {
  const points = [commands[0].points];
  function appendCurve(curve, depth) {
    const chord = length(curve[0], curve.at(-1));
    const hull = curve.slice(1).reduce((sum, p, index) => sum + length(curve[index], p), 0);
    if (hull - chord <= 0.1 || depth === 7 || points.length >= 256) {
      points.push(curve.at(-1));
      return;
    }
    const start = [curve[0]];
    const end = [curve.at(-1)];
    let level = curve;
    while (level.length > 1) {
      level = level.slice(1).map((p, index) => midpoint(level[index], p));
      start.push(level[0]);
      end.unshift(level.at(-1));
    }
    appendCurve(start, depth + 1);
    appendCurve(end, depth + 1);
  }
  for (const { kind, points: values } of commands.slice(1)) {
    if (kind === "L") {
      points.push(values);
      continue;
    }
    remember("curved connectors");
    const curve = [points.at(-1)];
    for (let index = 0; index < values.length; index += 2) curve.push(values.slice(index, index + 2));
    appendCurve(curve, 0);
  }
  return points;
}

export function halfway(points) {
  const segments = points.slice(1).map((point, index) => length(points[index], point));
  let remaining = segments.reduce((total, size) => total + size, 0) / 2;
  for (const [index, size] of segments.entries()) {
    if (size > 0 && remaining <= size) {
      const start = points[index];
      const finish = points[index + 1];
      const fraction = remaining / size;
      return start.map((value, axis) => value + (finish[axis] - value) * fraction);
    }
    remaining -= size;
  }
  return points[0];
}
