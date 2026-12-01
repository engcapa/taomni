import { AnnotationMode, TextLayer } from "pdfjs-dist/legacy/build/pdf.mjs";
import { canvasScale } from "./pdfGeometry.js";
import { normalizePdfText } from "./pdfNavigation.js";
import { PdfMarkupLayer } from "./PdfMarkupLayer.jsx";
import { PdfPageFields } from "./PdfPageFields.jsx";

const { React } = globalThis.__taomniHost;
const { useEffect, useMemo, useRef, useState } = React;

export function PdfPage({
  page, number, sourceNumber, scale, rotation, current, highlight, label, formRevision, markup, pageFields,
}) {
  const canvas = useRef(null);
  const layer = useRef(null);
  const textSpans = useRef([]);
  const [textError, setTextError] = useState("");
  const [renderError, setRenderError] = useState("");
  const [painted, setPainted] = useState(null);
  const [index, setIndex] = useState(null);
  const viewport = useMemo(() => page.getViewport({ scale, rotation: (page.rotate + rotation) % 360 }),
    [page, scale, rotation]);

  useEffect(() => {
    const surface = canvas.current;
    const output = canvasScale(viewport.width, viewport.height, window.devicePixelRatio || 1);
    const width = Math.max(1, Math.floor(viewport.width * output));
    const height = Math.max(1, Math.floor(viewport.height * output));
    let cancelled = false;
    let render;
    async function drawCanvas() {
      if (surface.width !== width) surface.width = width;
      if (surface.height !== height) surface.height = height;
      render = page.render({ canvas: surface, viewport, transform: [output, 0, 0, output, 0, 0],
        annotationMode: AnnotationMode.ENABLE_STORAGE });
      await render.promise;
      if (!cancelled) {
        setPainted({ viewport, revision: formRevision });
        setRenderError("");
      }
    }
    void drawCanvas().catch((reason) => { if (!cancelled) setRenderError(String(reason)); });
    return () => {
      cancelled = true;
      render?.cancel();
    };
  }, [page, viewport, formRevision]);

  useEffect(() => {
    const container = layer.current;
    const text = new TextLayer({ textContentSource: page.streamTextContent(), container, viewport });
    const sideways = viewport.rotation % 180 !== 0;
    container.style.width = `${sideways ? viewport.height : viewport.width}px`;
    container.style.height = `${sideways ? viewport.width : viewport.height}px`;
    let cancelled = false;
    void text.render().then(() => {
      if (!cancelled) {
        textSpans.current = text.textDivs;
        setIndex(viewport);
        setTextError("");
      }
    }).catch((reason) => { if (!cancelled) setTextError(String(reason)); });
    return () => {
      cancelled = true;
      text.cancel();
      container.replaceChildren();
    };
  }, [page, viewport]);

  useEffect(() => {
    if (index !== viewport) return;
    for (const span of textSpans.current) {
      span.toggleAttribute("data-search-hit", Boolean(highlight && normalizePdfText(span.textContent ?? "").includes(highlight)));
    }
  }, [index, viewport, highlight]);

  const dimensions = { width: viewport.width, height: viewport.height, "--total-scale-factor": scale * page.userUnit };
  const ready = index === viewport && painted?.viewport === viewport && painted.revision === formRevision;
  const failure = textError || renderError;

  return <>
    {failure && <p role="alert" className="taoffice-pdf-error">{failure}</p>}
    {!failure && !painted && <p className="taoffice-pdf-page-status" role="status">{label("正在渲染页面…", "Rendering page…")}</p>}
    <div className="taoffice-pdf-page" style={dimensions}
      data-testid="taoffice-pdf-page" data-page={number} data-source-page={sourceNumber} data-rotation={rotation}
      data-scale={scale} data-current={current} aria-current={current ? "page" : undefined} data-ready={ready}>
      <canvas ref={canvas} aria-hidden="true" />
      <div ref={layer} className="textLayer" data-testid="taoffice-pdf-text" />
      {markup && <PdfMarkupLayer key={markup.tool} viewport={viewport} {...markup} label={label} />}
      {pageFields && <PdfPageFields layout={{ page, viewport }} sourceNumber={sourceNumber} label={label} {...pageFields} />}
    </div>
  </>;
}
