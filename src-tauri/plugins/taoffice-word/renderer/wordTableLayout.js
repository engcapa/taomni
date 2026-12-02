import { twips, TWIPS_PER_INCH } from "./wordFormatting.js";

const conditions = ["firstRow", "lastRow", "firstCol", "lastCol", "band1Vert", "band2Vert",
  "band1Horz", "band2Horz", "nwCell", "neCell", "swCell", "seCell"];
const conditionAttributes = ["firstRow", "lastRow", "firstColumn", "lastColumn", "oddVBand", "evenVBand",
  "oddHBand", "evenHBand", "firstRowFirstColumn", "firstRowLastColumn", "lastRowFirstColumn", "lastRowLastColumn"];
const cascade = ["wholeTable", "band1Vert", "band2Vert", "band1Horz", "band2Horz", "firstCol",
  "lastCol", "firstRow", "lastRow", "nwCell", "neCell", "swCell", "seCell"];

function cssWidth(model, element) {
  const value = model.attr(element, "w");
  const type = model.attr(element, "type");
  if (type === "pct") {
    const number = value?.endsWith("%") ? Number(value.slice(0, -1)) : Number(value) / 50;
    return number > 0 && number <= 100 ? number + "%" : undefined;
  }
  if (type !== "dxa") return undefined;
  const width = twips(value, null, 1, 31680);
  return width && width / TWIPS_PER_INCH + "in";
}

function borderCss(model, edge) {
  const type = model.attr(edge, "val");
  if (!type) return undefined;
  if (type === "none" || type === "nil") return "none";
  const rgb = model.attr(edge, "color");
  const size = Number(model.attr(edge, "sz"));
  const style = { dashed: "dashed", dotted: "dotted", double: "double" }[type] ?? "solid";
  return (size > 0 && size <= 768 ? size / 8 : 0.5) + "pt " + style + " " + (/^[a-f\d]{6}$/iu.test(rgb) ? "#" + rgb : "currentColor");
}

function cellConditions(model, ...nodes) {
  const active = new Set(["wholeTable"]);
  for (const node of nodes) {
    const mask = model.attr(node, "val") ?? "";
    conditions.forEach((name, index) => {
      const flag = model.attr(node, conditionAttributes[index]);
      if (flag == null ? mask[index] === "1" : ["true", "1", "on"].includes(flag)) active.add(name);
    });
  }
  return active;
}

export function wordTableStyles(model, parts) {
  const bytes = parts?.["word/styles.xml"];
  const root = bytes && new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml").documentElement;
  return new Map(model.children(root).filter(node => node.localName === "style" && model.attr(node, "type") === "table")
    .map(node => [model.attr(node, "styleId"), node]));
}

export function wordTableLayout(model, table, styles, contentChildren, blocks) {
  const { attr, child, children } = model;
  const props = child(table, "tblPr");
  const chain = [];
  let style = styles.get(attr(child(props, "tblStyle"), "val"));
  while (style && !chain.includes(style)) {
    chain.unshift(style);
    style = styles.get(attr(child(style, "basedOn"), "val"));
  }
  const tableProperties = [...chain.map(item => child(item, "tblPr")), props];
  const conditional = chain.flatMap(item => children(item).filter(node => node.localName === "tblStylePr"));
  const borderLayers = tableProperties.map(item => child(item, "tblBorders")).filter(Boolean);
  const grid = children(child(table, "tblGrid")).filter(node => node.localName === "gridCol")
    .map(node => twips(attr(node, "w"), 0, 1, 31680));
  const total = grid.reduce((sum, width) => sum + width, 0);
  const columns = total && grid.every(Boolean) ? grid.map(width => 100 * width / total + "%") : [];
  const width = cssWidth(model, child(props, "tblW")) ?? (columns.length ? total / TWIPS_PER_INCH + "in" : undefined);
  const rowNodes = contentChildren(table).filter(node => node.localName === "tr");
  const rowHeights = [];
  const rows = rowNodes.map((row, r) => {
    const rowPr = child(row, "trPr");
    const height = twips(attr(child(rowPr, "trHeight"), "val"), 0, 1, 31680);
    rowHeights.push(height ? height / TWIPS_PER_INCH + "in" : undefined);
    const cells = contentChildren(row).filter(node => node.localName === "tc");
    return cells.map((cell, c) => {
      const tcPr = child(cell, "tcPr");
      const flags = cellConditions(model, child(rowPr, "cnfStyle"), child(tcPr, "cnfStyle"));
      const layers = cascade.filter(name => flags.has(name)).flatMap(name => conditional
        .filter(item => attr(item, "type") === name).map(item => child(item, "tcPr")));
      const properties = [...chain.map(item => child(item, "tcPr")), ...layers, tcPr].filter(Boolean);
      const cellStyle = {};
      for (const [side, source] of [["Top", r === 0 ? "top" : "insideH"], ["Bottom", r === rowNodes.length - 1 ? "bottom" : "insideH"],
        ["Left", c === 0 ? "left" : "insideV"], ["Right", c === cells.length - 1 ? "right" : "insideV"]]) {
        const edges = [...borderLayers.map(item => child(item, source)),
          ...properties.map(item => child(child(item, "tcBorders"), side.toLowerCase()))];
        const css = borderCss(model, edges.filter(Boolean).at(-1));
        if (css) cellStyle["border" + side] = css;
      }
      const shading = properties.map(item => child(item, "shd")).filter(Boolean).at(-1);
      const fill = attr(shading, "fill");
      if (/^[a-f\d]{6}$/iu.test(fill)) cellStyle.backgroundColor = "#" + fill;
      const span = Number(attr(child(tcPr, "gridSpan"), "val"));
      return { span: Number.isInteger(span) && span > 0 && span <= 63 ? span : 1, style: cellStyle, blocks: blocks(cell) };
    });
  });
  return { rows, rowHeights, width, columns };
}
