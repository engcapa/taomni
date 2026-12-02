export const PDF_TEXT_MARKUP_LIMIT = 128;
export const PDF_HIGHLIGHT_COLORS = [
  ["yellow", "#FFE27A", "黄色", "Yellow"],
  ["green", "#B9FBC0", "绿色", "Green"],
  ["blue", "#A0C4FF", "蓝色", "Blue"],
  ["pink", "#FFADAD", "粉色", "Pink"],
];
export const PDF_DEFAULT_HIGHLIGHT = PDF_HIGHLIGHT_COLORS[0][1];
export const PDF_MARKUP_APPEARANCE = {
  highlight: { subtype: "Highlight", color: PDF_DEFAULT_HIGHLIGHT },
  underline: { subtype: "Underline", color: "#0078D6" },
  strikeout: { subtype: "StrikeOut", color: "#E32121" },
};

function textLayer(node) {
  return (node?.parentElement?.closest(".textLayer") ?? node?.closest?.(".textLayer"));
}

export function pdfTextSelection(container) {
  if (!container) return null;
  const selection = container.ownerDocument.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount !== 1) return null;
  const range = selection.getRangeAt(0);
  const layer = textLayer(range.startContainer);
  if (!layer || textLayer(range.endContainer) !== layer || !container.contains(layer)) return null;
  const page = layer.parentElement;
  return page?.dataset.ready === "true" ? { selection, range, layer, page } : null;
}

const cornerOrder = [
  [0, 1, 2, 3], [1, 3, 0, 2], [3, 2, 1, 0], [2, 0, 3, 1],
];

export function pdfTextQuad(rect, pageBounds, viewport, textAngle = 0) {
  const quarterTurn = Math.round(textAngle / 90);
  if (Math.abs(textAngle - quarterTurn * 90) > 0.01) return null;
  const left = Math.max(rect.left, pageBounds.left);
  const top = Math.max(rect.top, pageBounds.top);
  const right = Math.min(rect.right, pageBounds.right);
  const bottom = Math.min(rect.bottom, pageBounds.bottom);
  if (left >= right || top >= bottom || !pageBounds.width || !pageBounds.height) return [];
  const corners = [[left, top], [right, top], [left, bottom], [right, bottom]];
  const turns = ((viewport.rotation / 90 + quarterTurn) % 4 + 4) % 4;
  return cornerOrder[turns].flatMap((index) => {
    const [x, y] = corners[index];
    return viewport.convertToPdfPoint(
      (x - pageBounds.left) * viewport.width / pageBounds.width,
      (y - pageBounds.top) * viewport.height / pageBounds.height,
    );
  });
}

export function selectedPdfTextQuads({ range, layer, page }, viewport) {
  const owner = layer.ownerDocument;
  const bounds = page.getBoundingClientRect();
  const reader = owner.createTreeWalker(layer, owner.defaultView.NodeFilter.SHOW_TEXT);
  const part = owner.createRange();
  const quads = [];
  for (let node = reader.nextNode(); node; node = reader.nextNode()) {
    if (!range.intersectsNode(node)) continue;
    const start = range.startContainer === node ? range.startOffset : 0;
    const end = range.endContainer === node ? range.endOffset : node.length;
    if (start >= end || !node.data.slice(start, end).trim()) continue;
    part.setStart(node, start);
    part.setEnd(node, end);
    const textAngle = parseFloat(node.parentElement?.style.getPropertyValue("--rotate")) || 0;
    for (const rect of part.getClientRects()) {
      const quad = pdfTextQuad(rect, bounds, viewport, textAngle);
      if (!quad) return [];
      if (!quad.length) continue;
      if (quads.length === PDF_TEXT_MARKUP_LIMIT) return [];
      quads.push(quad);
    }
  }
  return quads;
}

export function textMarkupLine([x1, y1, x2, y2, x3, y3, x4, y4], kind) {
  const shift = kind === "underline" ? 0.92 : 0.58;
  return {
    points: [[x1 + (x3 - x1) * shift, y1 + (y3 - y1) * shift],
      [x2 + (x4 - x2) * shift, y2 + (y4 - y2) * shift]],
    width: Math.max(0.5, Math.min(3, Math.hypot(x3 - x1, y3 - y1) * 0.07)),
  };
}
