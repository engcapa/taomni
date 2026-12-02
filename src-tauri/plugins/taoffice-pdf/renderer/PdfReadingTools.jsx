import { Hand, TextSelect } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";

export function PdfReadingTools({ label, ready, readingTool, onChange }) {
  return <div className="taoffice-pdf-reading-tools" role="group" aria-label={label("阅读工具", "Reading tools")}>
    <IconButton className="taomni-btn taoffice-pdf-reading-button" data-variant="ghost"
      data-testid="taoffice-pdf-select-tool" label={label("选择文字", "Select text")}
      aria-pressed={readingTool === "select"} disabled={!ready} onClick={() => onChange("select")}>
      <TextSelect size={16} aria-hidden="true" />
    </IconButton>
    <IconButton className="taomni-btn taoffice-pdf-reading-button" data-variant="ghost"
      data-testid="taoffice-pdf-hand-tool" label={label("手形拖阅", "Hand tool")}
      aria-pressed={readingTool === "hand"} disabled={!ready} onClick={() => onChange("hand")}>
      <Hand size={16} aria-hidden="true" />
    </IconButton>
  </div>;
}
