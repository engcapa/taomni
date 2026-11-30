import { deflateSync, strToU8 } from "fflate";
import { bounds, connectorPoints, halfway, isRectangle, number, pathBounds, readPath, rectPath, stencilPath, unionBox } from "./visioDrawioGeometry.js";
import { escapeXml, markers, paint, presentation, PT, textLabel } from "./visioDrawioStyle.js";

const MAX_BYTES = 20 * 1024 * 1024;
const MAX_CELLS = 10_000;
const encoder = new TextEncoder();
const safeBitmap = /^data:image\/(png|jpeg|gif|webp|bmp);base64,([a-z0-9+/=\s]+)$/iu;
const names = new Set(["path", "rect", "circle", "ellipse", "polygon", "polyline", "line", "text", "image", "g"]);
const visibility = (props) => props.display !== "none" && props.visibility !== "hidden" && props.opacity !== "0";
const attr = (node, name) => parseFloat(node.getAttribute(name) ?? "0");

function primitive(node) {
  if (node.localName === "path") return readPath(node.getAttribute("d"));
  if (node.localName === "rect") return rectPath(...["x", "y", "width", "height"].map((key) => attr(node, key)));
  if (node.localName === "line") return [{ kind: "M", points: [attr(node, "x1"), attr(node, "y1")] },
    { kind: "L", points: [attr(node, "x2"), attr(node, "y2")] }];
  const values = node.getAttribute("points")?.trim().split(/[\s,]+/u).map(Number) ?? [];
  if (values.length < 4 || values.length % 2 || !values.every(Number.isFinite)) return null;
  const points = [];
  for (let index = 0; index < values.length; index += 2) {
    points.push({ kind: index === 0 ? "M" : "L", points: values.slice(index, index + 2) });
  }
  if (node.localName === "polygon") points.push({ kind: "Z", points: [] });
  return points;
}

function shape(node, props, definitions, glue, remember) {
  const style = paint(props, definitions, remember);
  if (node.localName === "circle" || node.localName === "ellipse") {
    const rx = attr(node, node.localName === "circle" ? "r" : "rx");
    const ry = attr(node, node.localName === "circle" ? "r" : "ry");
    return { kind: "shape", box: { x: attr(node, "cx") - rx, y: attr(node, "cy") - ry, width: rx * 2, height: ry * 2 },
      style: { ...style, shape: "ellipse" } };
  }
  const commands = primitive(node);
  if (!commands) return null;
  const openPath = commands.length > 1 && commands.slice(1).every(({ kind }) => ["L", "C", "Q"].includes(kind));
  if (style.fillColor === "none" && style.strokeColor !== "none" && openPath
    && (glue || props["marker-start"] || props["marker-end"] || commands.every(({ kind }) => ["M", "L"].includes(kind)))) {
    const points = connectorPoints(commands, remember);
    return { kind: "edge", box: bounds(points), points, style: { ...style, ...markers(props, definitions), noEdgeStyle: 1 } };
  }
  const box = pathBounds(commands);
  return { kind: "shape", box, commands, style: {
    ...style, shape: isRectangle(commands, box) ? "rectangle" : undefined,
    ...(node.hasAttribute("rx") ? { rounded: 1, absoluteArcSize: 1, arcSize: number(attr(node, "rx") * PT * 2) } : {}),
  } };
}

function image(node) {
  const source = node.getAttribute("href") ?? node.getAttributeNS("http://www.w3.org/1999/xlink", "href");
  const match = safeBitmap.exec(source ?? "");
  if (!match) return null;
  const [x, y, width, height] = ["x", "y", "width", "height"].map((key) => attr(node, key));
  const transform = node.getAttribute("transform") ?? "";
  const flip = /scale\(\s*(-?1)[ ,]+(-?1)\s*\)/u.exec(transform);
  const rotate = /rotate\(\s*([-\d.]+)/u.exec(transform)?.[1];
  const flipH = flip?.[1] === "-1";
  const flipV = flip?.[2] === "-1";
  const rotation = number(Number(rotate ?? 0) * (flipH !== flipV ? -1 : 1));
  return { kind: "image", box: { x, y, width, height }, style: { shape: "image", imageAspect: 0,
    image: `data:image/${match[1]},${match[2].replace(/\s/gu, "")}`,
    ...(rotation ? { rotation } : {}), ...(flipH ? { flipH: 1 } : {}), ...(flipV ? { flipV: 1 } : {}) } };
}

function mergePaint(first, second) {
  if (first?.kind !== "shape" || second?.kind !== "shape" || !first.commands || !second.commands
    || (first.sourceId && second.sourceId && first.sourceId !== second.sourceId)
    || (first.style.fillColor !== "none" && second.style.fillColor !== "none")
    || (first.style.strokeColor !== "none" && second.style.strokeColor !== "none")
    || JSON.stringify(first.commands) !== JSON.stringify(second.commands)) return false;
  for (const [key, value] of Object.entries(second.style)) {
    if (value !== "none" && value !== undefined) first.style[key] = value;
  }
  return true;
}

function pageObjects(root, connections, remember) {
  const definitions = new Map([...root.querySelectorAll("defs [id]")].map((node) => [node.id, node]));
  const measure = typeof CanvasRenderingContext2D !== "undefined" ? document.createElement("canvas").getContext("2d") : null;
  let visited = 0;
  function children(node, props, depth, owner) {
    const collected = [];
    for (const child of node.children) {
      if (child.localName === "defs" || child.localName === "title" || child.localName === "desc") continue;
      const item = read(child, props, depth, owner);
      if (item && !mergePaint(collected.at(-1), item)) collected.push(item);
    }
    return collected;
  }
  function read(node, inherited, depth, owner) {
    if (++visited > MAX_CELLS * 3 || depth > 80) throw new Error("The Visio diagram exceeds the editable shape limit.");
    const props = presentation(node, inherited);
    if (!visibility(props)) return null;
    const sourceId = /^LayerVisioid(\d+)$/u.exec(node.id)?.[1];
    const glue = connections?.has(sourceId ?? owner);
    let result;
    if (node.localName === "g") {
      if (node.hasAttribute("transform")) remember("transforms");
      const items = children(node, props, depth + 1, sourceId ?? owner);
      if (!items.length) return null;
      if (items.length === 1 && !(/^Group/u.test(node.id) && items[0].kind !== "edge")) {
        result = items[0];
      } else {
        const artwork = items.filter((item) => item.kind !== "text");
        // Keep a single Visio path and its caption under the draggable path
        // cell. Attaching the edge to a separate wrapper leaves it behind
        // when draw.io lets the user drag the path itself.
        if (sourceId && artwork.length === 1 && artwork[0].kind !== "group") {
          result = { ...artwork[0], items: [...(artwork[0].items ?? []), ...items.filter((item) => item.kind === "text")] };
        } else {
          result = { kind: "group", items, box: unionBox(artwork.length ? artwork : items) };
        }
      }
    } else if (node.localName === "text") result = textLabel(node, props, measure);
    else if (node.localName === "image") result = image(node);
    else if (names.has(node.localName)) result = shape(node, props, definitions, glue, remember);
    if (!result) {
      if (node.localName !== "text") remember("objects");
      return null;
    }
    if (!Object.values(result.box).every((value) => Number.isFinite(value) && Math.abs(value) <= 300_000)) {
      remember("objects");
      return null;
    }
    return sourceId && !result.sourceId ? { ...result, sourceId } : result;
  }
  return children(root, presentation(root), 0);
}

function restoreGroups(objects, parents) {
  if (!parents?.size) return objects;
  const result = [];
  const groups = new Map();
  const groupIds = new Set(parents.values());
  function groupFor(id, depth = 0) {
    if (depth > 80) throw new Error("The Visio diagram exceeds the editable group limit.");
    if (groups.has(id)) return groups.get(id);
    const group = { kind: "group", sourceId: id, items: [] };
    const parent = parents.get(id);
    const siblings = parent ? groupFor(parent, depth + 1).items : result;
    groups.set(id, group);
    siblings.push(group);
    return group;
  }
  for (const item of objects) {
    if (groupIds.has(item.sourceId)) {
      groupFor(item.sourceId).items.push({ ...item, sourceId: undefined });
    } else {
      const parent = parents.get(item.sourceId);
      (parent ? groupFor(parent).items : result).push(item);
    }
  }
  // The ancestors are created before their children. Resolve their geometry
  // from the visible artwork even when the Visio group itself has no path.
  for (const group of [...groups.values()].reverse()) group.box = unionBox(group.items);
  return result;
}

function compressedStencil(commands, box, style) {
  const fill = style.fillColor === "none" ? "" : "fill";
  const stroke = style.strokeColor === "none" ? "" : "stroke";
  const draw = fill + stroke;
  const source = `<shape name="Visio geometry" w="${number(Math.max(1, box.width))}" h="${number(Math.max(1, box.height))}" aspect="variable" strokewidth="inherit"><foreground><path>${stencilPath(commands, box)}</path>${draw ? `<${draw}/>` : ""}</foreground></shape>`;
  const bytes = deflateSync(strToU8(encodeURIComponent(source)));
  const blocks = [];
  for (let offset = 0; offset < bytes.length; offset += 8192) blocks.push(String.fromCharCode(...bytes.subarray(offset, offset + 8192)));
  return "stencil(" + btoa(blocks.join("")) + ")";
}

function serializeStyle(style) {
  return Object.entries(style).filter(([, value]) => value !== undefined)
    .map(([key, value]) => `${key}=${value};`).join("");
}

function vertices(objects, count) {
  const cells = [];
  const bySource = new Map();
  const visit = (item, parent, origin) => {
    count();
    const id = `visio-${cells.length + 2}`;
    const cell = { ...item, id, parent, origin };
    cells.push(cell);
    if (item.sourceId && item.kind !== "edge" && item.kind !== "text") {
      bySource.set(item.sourceId, bySource.has(item.sourceId) ? null : cell);
    }
    for (const nested of item.items ?? []) {
      if (item.kind === "edge") visit({ ...nested, edge: cell }, id, origin);
      else visit(nested, id, [item.box.x, item.box.y]);
    }
  };
  for (const item of objects) visit(item, "1", [0, 0]);
  return { cells, bySource };
}

function attachNear(point, candidates, edge) {
  const [x, y] = point;
  let winner = null;
  const tolerance = 2.5;
  let distance = tolerance;
  for (const cell of candidates) {
    if (edge.parent === cell.id || cell.kind === "edge" || cell.kind === "text" || !cell.box.width || !cell.box.height) continue;
    const { x: left, y: top, width, height } = cell.box;
    if (x < left - tolerance || x > left + width + tolerance || y < top - tolerance || y > top + height + tolerance) continue;
    const current = Math.min(Math.abs(x - left), Math.abs(x - left - width), Math.abs(y - top), Math.abs(y - top - height));
    if (current >= tolerance) continue;
    if (Math.abs(current - distance) < 0.05) {
      winner = null;
    } else if (current < distance) {
      distance = current;
      winner = cell;
    }
  }
  return winner;
}

function cellXml(item, context) {
  const { id, parent, box, origin } = item;
  const common = `id="${id}" parent="${parent}"`;
  const style = { rounded: 0, shadow: 0, ...item.style };
  const point = ([x, y], name = "") => `<mxPoint x="${number((x - origin[0]) * PT)}" y="${number((y - origin[1]) * PT)}"${name ? ` as="${name}"` : ""}/>`;
  if (item.kind === "edge") {
    const [start] = item.points;
    const finish = item.points.at(-1);
    const links = context.connections?.get(item.sourceId);
    const terminalCell = (side, at) => {
      const match = context.connections ? context.bySource.get(links?.[side]) : attachNear(at, context.candidates, item);
      return match?.box.width && match.box.height ? match : null;
    };
    const source = terminalCell("start", start);
    const target = terminalCell("finish", finish);
    if ((links?.start && !source) || (links?.finish && !target) || links?.start === null || links?.finish === null) {
      context.remember("connections");
    }
    const terminal = (at, node, end) => {
      if (!node) return "";
      style[`${end}X`] = number((at[0] - node.box.x) / node.box.width);
      style[`${end}Y`] = number((at[1] - node.box.y) / node.box.height);
      style[`${end}Perimeter`] = 0;
      return ` ${end === "exit" ? "source" : "target"}="${node.id}"`;
    };
    const attachments = terminal(start, source, "exit") + terminal(finish, target, "entry");
    const bend = item.points.slice(1, -1).map((value) => point(value)).join("");
    return `<mxCell ${common} edge="1"${attachments} style="${escapeXml(serializeStyle(style))}"><mxGeometry relative="1" as="geometry">${!source ? point(start, "sourcePoint") : ""}${!target ? point(finish, "targetPoint") : ""}${bend ? `<Array as="points">${bend}</Array>` : ""}</mxGeometry></mxCell>`;
  }
  if (item.kind === "group") Object.assign(style, { shape: "group", collapsible: 0,
    fillColor: "none", strokeColor: "none", pointerEvents: 0 });
  if (item.commands && !style.shape) style.shape = compressedStencil(item.commands, box, style);
  if (item.edge) {
    const middle = halfway(item.edge.points);
    const offset = `<mxPoint x="${number((box.x - middle[0] + box.width / 2) * PT)}" y="${number((box.y - middle[1] + box.height / 2) * PT)}" as="offset"/>`;
    return `<mxCell ${common} vertex="1" value="${escapeXml(item.value)}" style="${escapeXml(serializeStyle(style))}"><mxGeometry relative="1" width="${number(box.width * PT)}" height="${number(box.height * PT)}" as="geometry">${offset}</mxGeometry></mxCell>`;
  }
  const geometry = `x="${number((box.x - origin[0]) * PT)}" y="${number((box.y - origin[1]) * PT)}" width="${number(Math.max(1, box.width) * PT)}" height="${number(Math.max(1, box.height) * PT)}"`;
  const prefix = item.kind === "group" ? "group;" : "";
  return `<mxCell ${common} vertex="1" value="${escapeXml(item.value ?? "")}" style="${prefix}${escapeXml(serializeStyle(style))}"><mxGeometry ${geometry} as="geometry"/></mxCell>`;
}

export function exportVisioDrawio(pages) {
  let total = 0;
  let length = 0;
  const adjustments = new Set();
  const sheet = pages.map(({ page, connections, parents }, index) => {
    const root = new DOMParser().parseFromString(page.svg, "image/svg+xml").documentElement;
    const remember = (reason) => adjustments.add(reason);
    if (root.localName !== "svg") throw new Error("The Visio page could not be read.");
    const objects = restoreGroups(pageObjects(root, connections, remember), parents);
    const { cells, bySource } = vertices(objects, () => {
      if (++total > MAX_CELLS) throw new Error("A draw.io file supports up to 10,000 exported shapes.");
    });
    const context = { bySource, connections, remember, candidates: cells.filter((cell) => cell.parent === "1") };
    const parts = cells.map((item) => {
      const xml = cellXml(item, context);
      length += xml.length;
      if (length > MAX_BYTES) throw new Error("The Visio diagram exceeds the 20 MiB draw.io export limit.");
      return xml;
    });
    const model = `<mxGraphModel adaptiveColors="none" page="1" pageScale="1" grid="0" pageWidth="${number(page.width)}" pageHeight="${number(page.height)}"><root><mxCell id="0"/><mxCell id="1" parent="0"/>${parts.join("")}</root></mxGraphModel>`;
    return `<diagram id="page-${index + 1}" name="${escapeXml(page.name || `Page ${index + 1}`)}">${model}</diagram>`;
  });
  if (!total) throw new Error("No editable drawing objects were found on the selected pages.");
  const bytes = encoder.encode(`<?xml version="1.0" encoding="UTF-8"?><mxfile host="app.diagrams.net" agent="TaOffice Visio" compressed="false">${sheet.join("")}</mxfile>`);
  if (bytes.length > MAX_BYTES) throw new Error("The Visio diagram exceeds the 20 MiB draw.io export limit.");
  return { bytes, adjustments: [...adjustments] };
}
