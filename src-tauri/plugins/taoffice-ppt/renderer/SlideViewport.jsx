import { fitSlideZoom } from "./slideZoom.js";

const { React } = globalThis.__taomniHost;
const clamp = (value) => Math.max(0, Math.min(1, value));

export function SlideViewport({ size, zoom, onFitChange, description, busy, children }) {
  const viewport = React.useRef(null);
  const page = React.useRef(null);
  const center = React.useRef({ x: 0.5, y: 0.5 });
  const [available, setAvailable] = React.useState(null);
  const fit = available && fitSlideZoom(size, available);
  const percent = zoom ?? fit;
  const width = size.width * percent / 100;
  const height = size.height * percent / 100;

  React.useLayoutEffect(() => {
    const node = viewport.current;
    const observer = new ResizeObserver(([entry]) => {
      const bounds = entry.borderBoxSize?.[0];
      const padding = getComputedStyle(node);
      const width = bounds ? bounds.inlineSize - parseFloat(padding.paddingLeft) - parseFloat(padding.paddingRight) : entry.contentRect.width;
      const height = bounds ? bounds.blockSize - parseFloat(padding.paddingTop) - parseFloat(padding.paddingBottom) : entry.contentRect.height;
      if (width <= 0 || height <= 0) return;
      setAvailable((previous) => previous?.width === width && previous?.height === height ? previous : { width, height });
    });
    observer.observe(node, { box: "border-box" });
    return () => observer.disconnect();
  }, []);

  React.useLayoutEffect(() => {
    if (fit !== null) onFitChange?.(fit);
  }, [fit, onFitChange]);

  React.useLayoutEffect(() => {
    const node = viewport.current;
    const sheet = page.current;
    if (!sheet) return;
    node.scrollLeft = sheet.offsetLeft + width * center.current.x - node.clientWidth / 2;
    node.scrollTop = sheet.offsetTop + height * center.current.y - node.clientHeight / 2;
  }, [width, height, available]);

  function rememberCenter() {
    const node = viewport.current;
    const sheet = page.current;
    if (!sheet?.offsetWidth || !sheet.offsetHeight) return;
    center.current = {
      x: clamp((node.scrollLeft + node.clientWidth / 2 - sheet.offsetLeft) / sheet.offsetWidth),
      y: clamp((node.scrollTop + node.clientHeight / 2 - sheet.offsetTop) / sheet.offsetHeight),
    };
  }

  return <div ref={viewport} className="taoffice-ppt-slide taoffice-ppt-slide-viewport" aria-busy={busy} aria-label={description}
    data-testid="taoffice-ppt-slide-viewport" data-fit={zoom == null} data-zoom={percent ?? undefined}
    onScroll={rememberCenter}>
    {percent > 0 && <div ref={page} className="taoffice-ppt-slide-page" style={{ width, height }}
      data-testid="taoffice-ppt-slide-page">{children({ width, height })}</div>}
  </div>;
}
