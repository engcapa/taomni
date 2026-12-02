import { ChevronDown, Highlighter, Strikethrough, Underline } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ModuleActionMenu } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { PDF_HIGHLIGHT_COLORS, pdfTextSelection } from "./pdfTextMarkup.js";

const { React } = globalThis.__taomniHost;
const commands = [
  ["highlight", Highlighter, "高亮所选文字", "Highlight selection"],
  ["underline", Underline, "为所选文字加下划线", "Underline selection"],
  ["strikeout", Strikethrough, "为所选文字加删除线", "Strike through selection"],
];

export function PdfTextMarkupCommands({ label, viewport, disabled, areaTool, color, onColor, onMark }) {
  const explanation = React.useId();
  const [selected, setSelected] = React.useState(false);
  const [failure, setFailure] = React.useState(false);
  React.useEffect(() => {
    const container = viewport.current;
    if (!container) return;
    function updateSelection() {
      setSelected(Boolean(pdfTextSelection(container)));
      setFailure(false);
    }
    const owner = container.ownerDocument;
    owner.addEventListener("selectionchange", updateSelection);
    updateSelection();
    return () => owner.removeEventListener("selectionchange", updateSelection);
  }, [viewport]);

  const unavailable = disabled || areaTool || !selected;
  const selectedColor = PDF_HIGHLIGHT_COLORS.find(([, value]) => value === color);
  return <div className="taoffice-pdf-text-markup" role="group" aria-label={label("文本标记", "Text markup")}>
    {commands.map(([kind, Icon, zh, en]) => {
      const title = label(zh, en);
      return <div className="taoffice-pdf-mark-command" key={kind}>
        <Button variant="ghost" className="taoffice-pdf-mark-button"
          aria-label={title} data-taomni-tooltip={title} data-testid={`taoffice-pdf-text-markup-${kind}`}
          aria-disabled={Boolean(unavailable)} aria-describedby={explanation}
          onMouseDown={(event) => { if (!unavailable && event.button === 0) event.preventDefault(); }}
          onClick={() => {
            if (!unavailable) setFailure(!onMark(kind, kind === "highlight" ? color : undefined));
          }}>
          <Icon size={15} aria-hidden="true" />
          {kind === "highlight" && <span className="taoffice-pdf-highlight-swatch" aria-hidden="true" style={{ backgroundColor: color }} />}
        </Button>
        {kind === "highlight" && <ModuleActionMenu testId="taoffice-pdf-highlight-color"
          label={`${label("高亮颜色", "Highlight color")} · ${label(selectedColor[2], selectedColor[3])}`}
          closeLabel={label("关闭", "Close")}
          items={PDF_HIGHLIGHT_COLORS.map(([name, value, itemZh, itemEn]) => ({
            label: label(itemZh, itemEn),
            testId: `taoffice-pdf-highlight-color-${name}`,
            role: "menuitemradio",
            checked: color === value,
            detail: <span className="taoffice-pdf-palette-swatch" aria-hidden="true" style={{ backgroundColor: value }} />,
            onClick: () => onColor(value),
          }))}>
          <ChevronDown size={12} aria-hidden="true" />
        </ModuleActionMenu>}
      </div>;
    })}
    <span id={explanation} className="taoffice-pdf-mark-hint">
      {areaTool ? label("先切换到选择文本。", "Switch to Select text.")
        : label("选中同一页内的文本以添加标记。", "Select text on one page to add markup.")}
    </span>
    {failure && <span role="status">{label("无法标记此选区。请缩小选区或选择水平或垂直文字。",
      "This selection could not be marked. Select fewer words or choose horizontal or vertical text.")}</span>}
  </div>;
}
