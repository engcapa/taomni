import { PanelLeftClose } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs.tsx";
import { PdfOutline } from "./PdfNavigation.jsx";
import { PdfThumbnails } from "./PdfThumbnails.jsx";

const { React } = globalThis.__taomniHost;

export function PdfNavigationRail({ pdf, layout, page, active, formRevision, mode, focusPanel,
  onSelectPage, onGoSource, onClose, onMode, onThumbnailContextMenu, label }) {
  const id = React.useId();
  const tabs = [
    { mode: "thumbnails", label: label("缩略图", "Thumbnails"), testId: "taoffice-pdf-rail-thumbnails" },
    { mode: "outline", label: label("大纲", "Outline"), testId: "taoffice-pdf-rail-outline" },
  ];

  return <aside className="taoffice-pdf-rail" aria-label={label("PDF 文档导航", "PDF document navigation")}
    onKeyDown={(event) => {
      if (!active || event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229
        || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }}>
    <div className="taoffice-pdf-rail-header">
      <SectionTabs aria-label={label("文档导航方式", "Document navigation mode")}>
        {tabs.map((tab) => <button key={tab.mode} type="button" className="taomni-section-tab"
          {...sectionTab(mode === tab.mode)} id={`${id}-${tab.mode}`} aria-controls={`${id}-panel-${tab.mode}`}
          data-testid={tab.testId} onClick={() => onMode(tab.mode)}>{tab.label}</button>)}
      </SectionTabs>
      <IconButton className="taomni-btn taoffice-pdf-reading-button" data-variant="ghost"
        label={label("关闭文档导航", "Close document navigation")} onClick={onClose}>
        <PanelLeftClose size={14} aria-hidden="true" />
      </IconButton>
    </div>
    {tabs.map((tab) => <div key={tab.mode} id={`${id}-panel-${tab.mode}`} role="tabpanel"
      aria-labelledby={`${id}-${tab.mode}`} className="taoffice-pdf-rail-panel" hidden={mode !== tab.mode}>
      {tab.mode === mode && (mode === "thumbnails"
        ? <PdfThumbnails pdf={pdf} layout={layout} page={page} active={active} initialFocus={focusPanel}
          formRevision={formRevision} onSelect={onSelectPage} onContextMenu={onThumbnailContextMenu} label={label} />
        : <PdfOutline pdf={pdf} initialFocus={focusPanel} onGo={onGoSource} label={label} />)}
    </div>)}
  </aside>;
}
