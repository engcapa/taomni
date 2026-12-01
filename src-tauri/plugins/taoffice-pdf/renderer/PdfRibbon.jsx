import { ChevronDown, ChevronUp } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs.tsx";
import tabStyles from "../../../crates/taomni-plugin-api/frontend/ui/documentRibbonTabs.css?inline";

const { React } = globalThis.__taomniHost;

export function PdfRibbon({ label, ready, tab, expanded, activate, toggle, root, children }) {
  const id = React.useId();
  const tabs = [
    { name: "home", label: label("开始", "Home"), testId: "taoffice-pdf-ribbon-home" },
    { name: "page", label: label("页面", "Page"), testId: "taoffice-pdf-edit-toggle" },
    { name: "annotate", label: label("注释", "Annotate"), testId: "taoffice-pdf-ribbon-annotate" },
    { name: "form", label: label("表单", "Form"), testId: "taoffice-pdf-form-toggle" },
    { name: "protect", label: label("保护", "Protect"), testId: "taoffice-pdf-ribbon-protect" },
  ];
  return <div ref={root} className="taoffice-pdf-ribbon">
    <style>{tabStyles}</style>
    <div className="taoffice-pdf-ribbon-nav">
      <SectionTabs aria-label={label("PDF 功能区", "PDF ribbon")} className="taoffice-ribbon-tabs taoffice-pdf-ribbon-tabs">
        {tabs.map((entry) => <button key={entry.name} type="button" className="taomni-section-tab"
          {...sectionTab(tab === entry.name)} id={`${id}-${entry.name}`}
          aria-controls={`${id}-panel-${entry.name}`} disabled={!ready && entry.name !== "home"}
          onClick={() => activate(entry.name)} data-testid={entry.testId}>{entry.label}</button>)}
      </SectionTabs>
      <IconButton data-testid="taoffice-pdf-ribbon-expand"
        label={expanded ? label("折叠功能区", "Collapse ribbon") : label("展开功能区", "Expand ribbon")}
        aria-expanded={expanded} aria-controls={`${id}-panel-${tab}`} onClick={toggle}>
        {expanded ? <ChevronUp size={14} aria-hidden="true" /> : <ChevronDown size={14} aria-hidden="true" />}
      </IconButton>
    </div>
    {tabs.map((entry) => <div key={entry.name} id={`${id}-panel-${entry.name}`} className="taoffice-pdf-ribbon-panel"
      role="tabpanel" aria-labelledby={`${id}-${entry.name}`} hidden={!expanded || tab !== entry.name}>
      {expanded && tab === entry.name && children(entry.name)}
    </div>)}
  </div>;
}
