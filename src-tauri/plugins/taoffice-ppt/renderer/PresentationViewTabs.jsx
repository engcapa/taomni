import { LayoutGrid, NotebookPen, PanelsTopLeft } from "lucide-react";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs.tsx";

export const presentationViews = [
  { id: "normal", icon: PanelsTopLeft, zh: "普通视图", en: "Normal view" },
  { id: "sorter", icon: LayoutGrid, zh: "幻灯片浏览", en: "Slide Sorter" },
  { id: "notes", icon: NotebookPen, zh: "备注页", en: "Notes Page" },
];

export function PresentationViewTabs({ id, selected, change, label, compact, disabled }) {
  const location = compact ? "status" : "view";

  return <SectionTabs className="taoffice-ppt-view-tabs" data-compact={compact || undefined}
    aria-label={label("演示文稿视图", "Presentation views")}>
    {presentationViews.map(({ id: view, icon: Icon, zh, en }) => <button key={view} type="button"
      className="taomni-section-tab" {...sectionTab(selected === view)} id={id + "-" + location + "-" + view}
      data-testid={"taoffice-ppt-" + location + "-" + view} aria-controls={id + "-" + view}
      aria-label={compact ? label(zh, en) : undefined} data-taomni-tooltip={compact ? label(zh, en) : undefined}
      disabled={disabled} onClick={() => change(view)}>
      <Icon size={compact ? 14 : 17} aria-hidden="true" />{!compact && label(zh, en)}
    </button>)}
  </SectionTabs>;
}
