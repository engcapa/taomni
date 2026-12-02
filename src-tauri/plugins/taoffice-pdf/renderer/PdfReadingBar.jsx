import { ChevronLeft, ChevronRight, LockKeyhole, Minus, Plus, RotateCw } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { MAX_PAGE_SCALE, MIN_PAGE_SCALE, pageNumber } from "./pdfGeometry.js";

const { React } = globalThis.__taomniHost;
const MIN_PERCENT = MIN_PAGE_SCALE * 100;
const MAX_PERCENT = MAX_PAGE_SCALE * 100;
const READING_BUTTON = "taomni-btn taoffice-pdf-reading-button";

function PdfZoomControls({ scale, changeZoom, setZoom, rotate, ready, label }) {
  const percent = scale === null ? MIN_PERCENT : Math.round(scale * 100);
  const disabled = !ready || scale === null;
  const zoomOut = label("缩小", "Zoom out");
  const zoomIn = label("放大", "Zoom in");
  const rangeLabel = label("页面缩放", "Page zoom");

  function moveSlider(event) {
    const delta = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[event.key];
    const limit = { Home: MIN_PERCENT, End: MAX_PERCENT }[event.key];
    if ((!delta && !limit) || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const next = limit ?? Math.max(MIN_PERCENT, Math.min(MAX_PERCENT, percent + delta));
    if (next !== percent) setZoom(next / 100);
  }

  return <div className="taoffice-pdf-zoom-controls" role="group" aria-label={rangeLabel}>
    <IconButton className={READING_BUTTON} data-variant="ghost" data-testid="taoffice-pdf-zoom-out" label={zoomOut}
      disabled={disabled || scale <= MIN_PAGE_SCALE}
      hint={!disabled && scale <= MIN_PAGE_SCALE ? label("已达最小缩放 20%", "Minimum zoom is 20%") : undefined}
      onClick={() => changeZoom(-1)}><Minus size={14} aria-hidden="true" /></IconButton>
    <input type="range" className="taoffice-pdf-zoom-slider" data-testid="taoffice-pdf-zoom-slider" aria-label={rangeLabel}
      aria-valuetext={disabled ? undefined : `${percent}%`} min={MIN_PERCENT} max={MAX_PERCENT} step={1}
      value={percent} disabled={disabled} onChange={(event) => setZoom(Number(event.currentTarget.value) / 100)}
      onKeyDown={moveSlider} />
    <IconButton className={READING_BUTTON} data-variant="ghost" data-testid="taoffice-pdf-zoom-in" label={zoomIn}
      disabled={disabled || scale >= MAX_PAGE_SCALE}
      hint={!disabled && scale >= MAX_PAGE_SCALE ? label("已达最大缩放 400%", "Maximum zoom is 400%") : undefined}
      onClick={() => changeZoom(1)}><Plus size={14} aria-hidden="true" /></IconButton>
    <span className="tabular-nums taoffice-pdf-zoom-value" aria-label={label("缩放比例", "Zoom level")}>
      {disabled ? "—" : `${percent}%`}
    </span>
    <IconButton className={READING_BUTTON} data-variant="ghost" data-testid="taoffice-pdf-rotate"
      disabled={disabled} label={label("向右旋转", "Rotate right")} onClick={rotate}>
      <RotateCw size={14} aria-hidden="true" />
    </IconButton>
  </div>;
}

export function PdfReadingBar({ ready, page, pageCount, pageInput, pageError, onPageInput, onPageError, go,
  scale, changeZoom, setZoom, rotate, encrypted, fillForm, onToggleFillForm, label }) {
  const pageErrorId = React.useId();
  return <footer className="taoffice-pdf-reading-bar" role="group" aria-label={label("页面导航和缩放", "Page navigation and zoom")}>
    <div className="taoffice-pdf-page-controls">
      <IconButton className={READING_BUTTON} data-variant="ghost" data-testid="taoffice-pdf-previous"
        label={label("上一页", "Previous page")} disabled={!ready || page <= 1} onClick={() => go(page - 1)}>
        <ChevronLeft size={14} aria-hidden="true" />
      </IconButton>
      <form onSubmit={(event) => {
        event.preventDefault();
        const number = pageNumber(pageInput, pageCount);
        if (number === null) onPageError(true);
        else go(number);
      }}>
        <input className="taomni-input" data-testid="taoffice-pdf-page-number" aria-label={label("页码", "Page number")}
          aria-invalid={pageError} aria-describedby={pageError ? pageErrorId : undefined}
          inputMode="numeric" value={pageInput} disabled={!ready}
          onChange={(event) => { onPageInput(event.target.value); onPageError(false); }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.keyCode === 229) {
              if (event.key === "Enter") event.preventDefault();
              return;
            }
            if (event.key === "Escape" && pageInput !== String(page)) {
              event.stopPropagation();
              go(page);
            }
          }} />
        <span data-testid="taoffice-pdf-page-count" className="tabular-nums">/ {pageCount || "—"}</span>
      </form>
      <IconButton className={READING_BUTTON} data-variant="ghost" data-testid="taoffice-pdf-next"
        label={label("下一页", "Next page")} disabled={!ready || page >= pageCount} onClick={() => go(page + 1)}>
        <ChevronRight size={14} aria-hidden="true" />
      </IconButton>
    </div>
    {encrypted && <p role="status" className="taoffice-pdf-security" data-testid="taoffice-pdf-security">
      <LockKeyhole size={14} aria-hidden="true" />{label("已加密 · 已解锁", "Encrypted · Unlocked")}
    </p>}
    {fillForm !== undefined && <Button variant="ghost" data-testid="taoffice-pdf-fill-mode"
      aria-pressed={fillForm} onClick={onToggleFillForm}>{label("填写表单", "Fill form")}</Button>}
    <PdfZoomControls scale={scale} changeZoom={changeZoom} setZoom={setZoom} rotate={rotate} ready={ready} label={label} />
    {pageError && <p role="alert" className="taoffice-pdf-page-error" id={pageErrorId} data-testid="taoffice-pdf-page-error">
      {label("请输入文档范围内的页码。", "Enter a page number within the document.")}
    </p>}
  </footer>;
}
