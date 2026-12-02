import { measurePdfPages, pdfPageAtOffset, pdfScrollAnchor, pdfStripHeight, PDF_PAGE_INSET } from "./pdfPageStrip.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
const EMPTY_MODELS = new Map();

export function usePdfPageStrip({ pdf, layout, viewport, page, jump, zoom, rotation, active, onPage }) {
  const [dimensions, setDimensions] = useState({ width: 0, height: 0 });
  const [offset, setOffset] = useState(0);
  const [loaded, setLoaded] = useState(null);
  const previous = useRef(null);
  const lastScroll = useRef(0);
  const { width, height } = dimensions;
  const models = loaded?.pdf === pdf ? loaded.pages : EMPTY_MODELS;
  const pages = useMemo(() => pdf && width ? measurePdfPages(layout, models, width, zoom, rotation) : [],
    [pdf, layout, models, width, zoom, rotation]);
  const first = Math.max(0, pdfPageAtOffset(pages, offset) - 1);
  const last = Math.min(pages.length - 1, pdfPageAtOffset(pages, offset + height) + 1);

  useLayoutEffect(() => {
    const element = viewport.current;
    function measure() {
      const { clientWidth, clientHeight } = element;
      if (!clientWidth || !clientHeight) return;
      setDimensions((current) => current.width === clientWidth && current.height === clientHeight
        ? current : { width: clientWidth, height: clientHeight });
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [viewport]);

  useLayoutEffect(() => {
    if (!active || !pages.length) return;
    const element = viewport.current;
    const before = previous.current;
    previous.current = { pdf, pages, jump, height };
    if (before?.pdf !== pdf || before.jump !== jump) {
      element.scrollLeft = 0;
      element.scrollTop = pages[page - 1].top - PDF_PAGE_INSET;
    } else if (before.pages !== pages) {
      element.scrollTop = pdfScrollAnchor(before.pages, pages, lastScroll.current);
    } else if (before.height !== height) {
      element.scrollTop = lastScroll.current;
    }
    lastScroll.current = element.scrollTop;
    setOffset(lastScroll.current);
  }, [active, pdf, pages, jump, page, height, viewport]);

  useEffect(() => {
    if (!active || !pdf) return;
    let alive = true;
    function update(number, model) {
      if (!alive) return;
      setLoaded((current) => {
        const cached = current?.pdf === pdf ? current.pages : EMPTY_MODELS;
        if (cached.has(number)) return current;
        return { pdf, pages: new Map(cached).set(number, model) };
      });
    }
    for (let index = first; index <= last; index++) {
      const { number } = layout[index];
      if (models.has(number)) continue;
      void pdf.getPage(number).then((page) => {
        const { width, height } = page.getViewport({ scale: 1 });
        update(number, { page, size: { width, height } });
      }).catch((error) => update(number, { error: String(error) }));
    }
    return () => { alive = false; };
  }, [active, pdf, layout, first, last, models]);

  function onScroll(event) {
    if (!active || !pages.length) return;
    const element = event.currentTarget;
    if (element.clientWidth !== width || element.clientHeight !== height) {
      if (element.clientWidth && element.clientHeight) {
        setDimensions({ width: element.clientWidth, height: element.clientHeight });
      }
      return;
    }
    const next = element.scrollTop;
    if (next === lastScroll.current) return;
    lastScroll.current = next;
    setOffset(next);
    const number = pdfPageAtOffset(pages, next + PDF_PAGE_INSET + 1) + 1;
    if (number !== page) onPage(number);
  }

  return {
    width,
    height: pdfStripHeight(pages.at(-1), height),
    scale: pages[page - 1]?.model?.page ? pages[page - 1].scale : null,
    visible: pages.slice(first, last + 1),
    first,
    onScroll,
  };
}
