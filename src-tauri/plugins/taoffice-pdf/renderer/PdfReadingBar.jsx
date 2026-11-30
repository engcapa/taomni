import { LockKeyhole } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { MAX_PAGE_SCALE, MIN_PAGE_SCALE, pageNumber } from "./pdfGeometry.js";

export function PdfReadingBar({ ready, page, pageCount, pageInput, pageError, onPageInput, onPageError, go,
  zoom, scale, changeZoom, rotate, encrypted, label }) {
  return <footer className="taoffice-pdf-reading-bar" role="group" aria-label={label("页面导航和缩放", "Page navigation and zoom")}>
    <Button data-testid="taoffice-pdf-previous" disabled={!ready || page <= 1} onClick={() => go(page - 1)}>
      {label("上一页", "Previous page")}
    </Button>
    <form onSubmit={(event) => {
      event.preventDefault();
      const number = pageNumber(pageInput, pageCount);
      if (number === null) onPageError(true);
      else go(number);
    }}>
      <input className="taomni-input" data-testid="taoffice-pdf-page-number" aria-label={label("页码", "Page number")}
        aria-invalid={pageError} inputMode="numeric" value={pageInput} disabled={!ready}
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
    <Button data-testid="taoffice-pdf-next" disabled={!ready || page >= pageCount} onClick={() => go(page + 1)}>
      {label("下一页", "Next page")}
    </Button>
    <Button data-testid="taoffice-pdf-zoom-out" disabled={!ready || scale === null || (zoom ?? scale) <= MIN_PAGE_SCALE}
      onClick={() => changeZoom(-1)}>{label("缩小", "Zoom out")}</Button>
    <span className="tabular-nums" aria-label={label("缩放比例", "Zoom level")}>
      {ready && scale !== null ? `${Math.round((zoom ?? scale) * 100)}%` : "—"}
    </span>
    <Button data-testid="taoffice-pdf-zoom-in" disabled={!ready || scale === null || (zoom ?? scale) >= MAX_PAGE_SCALE}
      onClick={() => changeZoom(1)}>{label("放大", "Zoom in")}</Button>
    <Button data-testid="taoffice-pdf-rotate" disabled={!ready} onClick={rotate}>{label("向右旋转", "Rotate right")}</Button>
    {encrypted && <p role="status" className="taoffice-pdf-security" data-testid="taoffice-pdf-security">
      <LockKeyhole size={14} aria-hidden="true" />{label("已加密 · 已解锁", "Encrypted · Unlocked")}
    </p>}
  </footer>;
}
