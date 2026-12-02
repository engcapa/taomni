import { ChevronLeft, ChevronRight } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";

export function PresentationNotesPage({ slide, count, select, description, width, height, busy, preview, notes, label }) {
  return <div className="taoffice-ppt-notes-page" data-testid="taoffice-ppt-notes-page">
    <div className="taoffice-ppt-notes-page-document">
      <header>
        <span>{description}</span>
        <div className="taoffice-ppt-page-navigation">
          <IconButton className="taomni-btn taoffice-ppt-zoom-button" data-variant="ghost"
            label={label("上一张幻灯片", "Previous slide")}
            data-testid="taoffice-ppt-notes-prev" disabled={slide === 0} onClick={() => select(slide - 1)}>
            <ChevronLeft size={14} aria-hidden="true" />
          </IconButton>
          <IconButton className="taomni-btn taoffice-ppt-zoom-button" data-variant="ghost"
            label={label("下一张幻灯片", "Next slide")}
            data-testid="taoffice-ppt-notes-next" disabled={slide === count - 1} onClick={() => select(slide + 1)}>
            <ChevronRight size={14} aria-hidden="true" />
          </IconButton>
        </div>
      </header>
      <div className="taoffice-ppt-notes-page-slide" aria-busy={busy}
        style={{ aspectRatio: width + " / " + height }}>{preview}</div>
      {notes}
    </div>
  </div>;
}
