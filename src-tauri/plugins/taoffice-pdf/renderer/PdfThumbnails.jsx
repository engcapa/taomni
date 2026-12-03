import { AnnotationMode } from "pdfjs-dist/legacy/build/pdf.mjs";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { thumbnailScale, thumbnailTarget } from "./pdfThumbnailGeometry.js";

const { React } = globalThis.__taomniHost;

function PdfThumbnail({ pdf, number, rotation, active, formRevision }) {
  const canvas = React.useRef(null);
  const [ready, setReady] = React.useState(false);

  React.useEffect(() => {
    if (!active) return;
    const surface = canvas.current;
    let alive = true;
    let rendering;
    const visible = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      visible.disconnect();
      setReady(false);
      void pdf.getPage(number).then((page) => {
        if (!alive) return false;
        const angle = (page.rotate + rotation) % 360;
        const full = page.getViewport({ scale: 1, rotation: angle });
        const scale = thumbnailScale(full.width, full.height, window.devicePixelRatio);
        if (scale === null) return false;
        const viewport = page.getViewport({ scale, rotation: angle });
        surface.width = Math.max(1, Math.round(viewport.width));
        surface.height = Math.max(1, Math.round(viewport.height));
        rendering = page.render({ canvas: surface, viewport, annotationMode: AnnotationMode.ENABLE_STORAGE });
        return rendering.promise.then(() => true);
      }).then((rendered) => {
        if (alive && rendered) setReady(true);
      }).catch(() => {});
    });
    visible.observe(surface);
    return () => {
      alive = false;
      visible.disconnect();
      rendering?.cancel();
    };
  }, [pdf, number, rotation, active, formRevision]);

  return <canvas ref={canvas} aria-hidden="true" data-ready={ready} />;
}

export function PdfThumbnails({ pdf, layout, page, active, formRevision, initialFocus, onSelect, onContextMenu, label }) {
  const selected = React.useRef(null);
  const focusSelection = React.useRef(initialFocus);
  const heading = label("页面缩略图", "Page thumbnails");

  React.useLayoutEffect(() => {
    if (!active) return;
    selected.current?.scrollIntoView({ block: "nearest" });
    if (focusSelection.current) {
      selected.current?.focus({ preventScroll: true });
      focusSelection.current = false;
    }
  }, [active, page, layout]);

  return <div className="taoffice-pdf-thumbnails" data-testid="taoffice-pdf-thumbnails"
    role="listbox" aria-label={heading} aria-orientation="vertical"
    onKeyDown={(event) => {
      if (!active || event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey
        || event.ctrlKey || event.metaKey) return;
      if (onContextMenu && (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) {
        const button = event.target.closest('[data-testid="taoffice-pdf-thumbnail"]');
        if (button) {
          event.preventDefault();
          event.stopPropagation();
          onContextMenu({
            position: Number(button.dataset.page),
            sourceNumber: Number(button.dataset.sourcePage),
            trigger: button,
            point: null,
          });
        }
        return;
      }
      if (event.shiftKey) return;
      const next = thumbnailTarget(event.key, page, layout.length);
      if (next === null) return;
      event.preventDefault();
      event.stopPropagation();
      if (next !== page) {
        focusSelection.current = true;
        onSelect(next);
      }
    }}>
    {layout.map(({ number, rotation }, index) => {
      const position = index + 1;
      const current = position === page;
      return <Button key={number} ref={current ? selected : null} role="option" aria-selected={current}
        aria-label={label(`第 ${position} 页`, `Page ${position}`)} tabIndex={current ? 0 : -1}
        data-testid="taoffice-pdf-thumbnail" data-page={position} data-source-page={number}
        onContextMenu={(event) => {
          if (!onContextMenu) return;
          event.preventDefault();
          event.stopPropagation();
          event.currentTarget.focus({ preventScroll: true });
          if (position !== page) onSelect(position);
          onContextMenu({
            position,
            sourceNumber: number,
            trigger: event.currentTarget,
            point: event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : null,
          });
        }}
        onClick={(event) => {
          if (position !== page) {
            focusSelection.current = event.currentTarget === document.activeElement;
            onSelect(position);
          }
        }}>
        <span className="taoffice-pdf-thumbnail-image">
          <PdfThumbnail pdf={pdf} number={number} rotation={rotation} active={active} formRevision={formRevision} />
        </span>
        <span aria-hidden="true">{position}</span>
      </Button>;
    })}
  </div>;
}
