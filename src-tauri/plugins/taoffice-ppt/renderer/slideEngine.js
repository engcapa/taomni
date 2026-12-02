import { unzipSync, zipSync } from "fflate";
import { PPTXViewer } from "pptxviewjs";

let viewer;
let canvas;
let working = false;
let rendered;
let source;
let currentEditor;

async function pngFromCanvas(canvas) {
  const blob = await new Promise((resolve, reject) => {
    canvas.toBlob((blob) => blob ? resolve(blob) : reject(new Error("Could not render the slide.")), "image/png");
  });
  return blob.arrayBuffer();
}

function thumbnailCanvas(source) {
  const thumbnail = document.createElement("canvas");
  const scale = Math.min(1, 288 / source.width, 216 / source.height);
  thumbnail.width = Math.max(1, Math.round(source.width * scale));
  thumbnail.height = Math.max(1, Math.round(source.height * scale));
  const context = thumbnail.getContext("2d");
  context.drawImage(source, 0, 0, thumbnail.width, thumbnail.height);
  return thumbnail;
}

// The editable DOM paints the glyphs. Render the same shape fill, picture and
// surrounding slide content underneath it, including transparent text boxes.
function canvasBytes(bytes, editing) {
  if (!editing) return bytes;
  const parts = unzipSync(new Uint8Array(bytes));
  const xml = new DOMParser().parseFromString(new TextDecoder().decode(parts[editing.path]), "application/xml");
  const root = xml.documentElement;
  const shapes = root.getElementsByTagNameNS(root.namespaceURI, "sp");
  for (const shape of shapes) {
    const id = shape.getElementsByTagNameNS(root.namespaceURI, "cNvPr")[0]?.getAttribute("id");
    if (id !== editing.id) continue;
    const text = shape.getElementsByTagNameNS(root.namespaceURI, "txBody")[0];
    text?.remove();
    break;
  }
  parts[editing.path] = new TextEncoder().encode(new XMLSerializer().serializeToString(xml));
  return zipSync(parts, { level: 0 }).buffer;
}

async function render({ bytes, index, width, height, thumbnailOnly, editing }) {
  if (bytes) source = bytes;
  if (bytes || currentEditor?.path !== editing?.path || currentEditor?.id !== editing?.id) {
    currentEditor = editing;
    viewer?.destroy();
    viewer = new PPTXViewer({
      enableThumbnails: false,
      autoExposeGlobals: true,
      autoChartRerenderDelayMs: 0,
      autoRenderFirstSlide: false,
    });
    canvas = document.createElement("canvas");
    await viewer.loadFile(canvasBytes(source, editing));
    viewer.setCanvas(canvas);
    rendered = undefined;
  }
  if (rendered?.index !== index || rendered.width !== width || rendered.height !== height) {
    canvas.style.width = width + "px";
    canvas.style.height = height + "px";
    await viewer.renderSlide(index, canvas);
    rendered = { index, width, height };
  }
  return pngFromCanvas(thumbnailOnly ? thumbnailCanvas(canvas) : canvas);
}

const { port1: port, port2: hostPort } = new MessageChannel();
port.onmessage = async ({ data }) => {
  if (working) return;
  working = true;
  try {
    const png = await render(data);
    // Transfer the bytes so object URLs are owned by the embedding WebView.
    port.postMessage({ id: data.id, png }, [png]);
  } catch {
    port.postMessage({ id: data.id, failed: true });
  } finally {
    working = false;
  }
};
window.parent.postMessage("taoffice-ppt-renderer", "*", [hostPort]);
window.addEventListener("pagehide", () => {
  port.close();
  viewer?.destroy();
}, { once: true });
