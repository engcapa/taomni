import { useId, useState } from "react";
import { SectionTabs, sectionTab } from "../../../src-tauri/crates/taomni-plugin-api/frontend/ui/SectionTabs";
import { Button } from "../ui/Button";
import { useViewerLabels } from "../viewer/viewerLabels";
import type { DocumentWorkspace } from "../../lib/documentWorkspaces";
import "../../../src-tauri/crates/taomni-plugin-api/frontend/ui/documentRibbonTabs.css";

type Label = readonly [string, string];
type Tab = { name: Label; commands: readonly Label[] };
const home: Label = ["开始", "Home"];
const insert: Label = ["插入", "Insert"];
const view: Tab = { name: ["视图", "View"], commands: [["缩小", "Zoom out"], ["放大", "Zoom in"]] };
const font: Label[] = [["加粗", "Bold"], ["斜体", "Italic"], ["下划线", "Underline"]];
const tabs: Partial<Record<DocumentWorkspace, Tab[]>> = {
  "taoffice-word": [
    { name: home, commands: [...font, ["查找", "Find"]] },
    { name: ["布局", "Layout"], commands: [["页边距", "Margins"], ["纸张方向", "Orientation"]] },
    { name: ["审阅", "Review"], commands: [["新建批注", "New comment"], ["修订", "Track changes"]] },
    view,
  ],
  "taoffice-excel": [
    { name: home, commands: [...font, ["边框", "Borders"], ["查找", "Find"]] },
    { name: insert, commands: [["表格", "Table"], ["图表", "Chart"]] },
    { name: ["数据", "Data"], commands: [["排序", "Sort"], ["筛选", "Filter"]] },
    { name: view.name, commands: [["冻结窗格", "Freeze panes"]] },
  ],
  "taoffice-ppt": [
    { name: home, commands: [["新建幻灯片", "New slide"], ...font] },
    { name: insert, commands: [["文本框", "Text box"], ["图片", "Picture"], ["形状", "Shapes"]] },
    { name: ["设计", "Design"], commands: [["版式", "Layout"]] },
    { name: ["切换", "Transitions"], commands: [["切换效果", "Transition effect"]] },
    { name: ["动画", "Animations"], commands: [["添加动画", "Add animation"]] },
    { name: ["幻灯片放映", "Slide Show"], commands: [["从头开始", "From beginning"]] },
    view,
  ],
  "taoffice-pdf": [
    { name: home, commands: [["手形工具", "Hand tool"], ["选择文本", "Select text"]] },
    { name: ["页面", "Page"], commands: [["旋转", "Rotate"], ["提取", "Extract"]] },
    { name: ["注释", "Annotate"], commands: [["高亮", "Highlight"], ["下划线", "Underline"]] },
    { name: ["表单", "Form"], commands: [["表单字段", "Form fields"]] },
    { name: ["保护", "Protect"], commands: [["涂黑", "Redact"]] },
  ],
};

export function WorkspaceRibbonTabs({ workspace }: { workspace: DocumentWorkspace }) {
  const label = useViewerLabels();
  const id = useId();
  const [selected, select] = useState(0);
  const entries = tabs[workspace];
  if (!entries) return null;
  return <>
    <SectionTabs className="taoffice-ribbon-tabs border-b border-[var(--taomni-divider)]" aria-label={label("功能区", "Ribbon")}>
      {entries.map(({ name }, index) => <button type="button" key={name[1]} className="taomni-section-tab"
        {...sectionTab(index === selected)} id={id + index} aria-controls={id + "-panel"} onClick={() => select(index)}>
        {label(...name)}
      </button>)}
    </SectionTabs>
    <div role="tabpanel" id={id + "-panel"} aria-labelledby={id + selected}
      className="flex flex-wrap items-center gap-1 border-b border-[var(--taomni-divider)] px-2 py-1">
      {entries[selected].commands.map((name) => <Button key={name[1]} variant="ghost" disabled>{label(...name)}</Button>)}
    </div>
  </>;
}
