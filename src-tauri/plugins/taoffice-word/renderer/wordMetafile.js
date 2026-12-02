import emf from "rtf.js/dist/EMFJS.bundle.js";
import wmf from "rtf.js/dist/WMFJS.bundle.js";

emf.loggingEnabled(false);
wmf.loggingEnabled(false);

// In an original 88-byte EMR_HEADER the description can occupy the bytes
// reserved by later EMF versions for the OpenGL extension. Render a copy
// without that optional description so a v1 producer is recognized correctly.
function renderBuffer(bytes, view, extension) {
  const size = view.getUint32(4, true);
  if (extension !== "emf" || size < 100 || size > bytes.length
    || view.getUint32(64, true) !== 88 || !view.getUint32(60, true)) return bytes.slice().buffer;
  const copy = new Uint8Array(bytes.length - size + 88);
  copy.set(bytes.subarray(0, 88));
  copy.set(bytes.subarray(size), 88);
  const header = new DataView(copy.buffer);
  header.setUint32(4, 88, true);
  header.setUint32(48, copy.length, true);
  header.setUint32(60, 0, true);
  header.setUint32(64, 0, true);
  return copy.buffer;
}

export function wordMetafileSvg(bytes, extension, width, height) {
  try {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    let x = width || 300;
    let y = height || 150;
    if (extension === "emf") {
      x = view.getInt32(16, true) - view.getInt32(8, true);
      y = view.getInt32(20, true) - view.getInt32(12, true);
    } else if (view.getUint32(0, true) === 0x9ac6cdd7) {
      x = view.getInt16(10, true) - view.getInt16(6, true);
      y = view.getInt16(12, true) - view.getInt16(8, true);
    }
    if (!(x > 0 && y > 0)) return null;
    const format = extension === "emf" ? emf : wmf;
    const renderer = new format.Renderer(renderBuffer(bytes, view, extension));
    const svg = renderer.render({ mapMode: 8, wExt: x, hExt: y, xExt: x, yExt: y,
      width: (width || x) + "px", height: (height || y) + "px" });
    if (extension === "emf") {
      const left = view.getInt32(8, true);
      const top = view.getInt32(12, true);
      if (left || top) {
        svg.setAttribute("viewBox", [left, top, x, y].join(" "));
        // GDI viewport groups may contain negative device coordinates.
        for (const viewport of svg.querySelectorAll("svg")) viewport.setAttribute("overflow", "visible");
      }
    }
    return new XMLSerializer().serializeToString(svg);
  } catch {
    return null;
  }
}
