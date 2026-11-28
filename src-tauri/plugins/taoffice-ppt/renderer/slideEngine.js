import { PPTXViewer } from "pptxviewjs";

let viewer;
let canvas;
let working = false;
let rendered;

async function pngFromCanvas(canvas) {
  const blob = await new Promise((resolve, reject) => {
    canvas.toBlob((blob) => blob ? resolve(blob) : reject(new Error("Could not render the slide.")), "image/png");
  });
  return blob.arrayBuffer();
}

function thumbnailCanvas(source) {
  const thumbnail = document.createElement("canvas");
  const scale = Math.min(1, 192 / source.width, 144 / source.height);
  thumbnail.width = Math.max(1, Math.round(source.width * scale));
  thumbnail.height = Math.max(1, Math.round(source.height * scale));
  const context = thumbnail.getContext("2d");
  context.drawImage(source, 0, 0, thumbnail.width, thumbnail.height);
  return thumbnail;
}

async function render({ bytes, index, width, height, thumbnailOnly }) {
  if (bytes) {
    viewer?.destroy();
    viewer = new PPTXViewer({
      enableThumbnails: false,
      autoExposeGlobals: true,
      autoChartRerenderDelayMs: 0,
      autoRenderFirstSlide: false,
    });
    canvas = document.createElement("canvas");
    await viewer.loadFile(bytes);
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
