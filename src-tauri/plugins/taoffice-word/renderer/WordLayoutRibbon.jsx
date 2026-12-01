import { IndentDecrease, IndentIncrease } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import {
  indentKey, INDENT_STEP, MAX_PARAGRAPH_INDENT, orientationKey, paragraphFormatting,
  sectionPaper, spacingKey, WORD_LINE_SPACING,
} from "./wordFormatting.js";

export function wordLayoutTab({ model, paragraph, draft, canEdit, label }) {
  const { section = model.sections.length - 1, line, indent } = paragraphFormatting(model, paragraph);
  const paper = sectionPaper(model, section);
  const orientation = orientationKey(section);
  const lineSpacing = spacingKey(paragraph);
  const indentation = indentKey(paragraph);
  const currentSpacing = Number(draft.edits.get(lineSpacing) ?? line);
  const currentIndent = Number(draft.edits.get(indentation) ?? indent);
  const paragraphDisabled = !canEdit || paragraph == null;
  return { id: "layout", label: label("布局", "Layout"), groups: [{
    label: label("页面设置", "Page Setup"),
    content: <label className="taoffice-word-layout-control">
      {label("纸张方向", "Orientation")}
      <select className="taomni-input" data-testid="taoffice-word-orientation" disabled={!canEdit}
        value={draft.edits.get(orientation) ?? paper.base}
        onChange={(event) => draft.edit(orientation, event.target.value, paper.base)}>
        <option value="portrait">{label("纵向", "Portrait")}</option>
        <option value="landscape">{label("横向", "Landscape")}</option>
      </select>
    </label>,
  }, {
    label: label("段落", "Paragraph"),
    content: <label className="taoffice-word-layout-control">
      {label("行距", "Line spacing")}
      <select className="taomni-input" data-testid="taoffice-word-line-spacing" disabled={paragraphDisabled}
        value={WORD_LINE_SPACING.includes(currentSpacing) ? currentSpacing : ""}
        onChange={(event) => draft.edit(lineSpacing, event.target.value, line == null ? null : String(line))}>
        <option value="" disabled>{label("当前行距", "Current spacing")}</option>
        <option value="240">{label("单倍行距", "Single")}</option>
        <option value="360">{label("1.5 倍行距", "1.5 lines")}</option>
        <option value="480">{label("2 倍行距", "Double")}</option>
      </select>
    </label>,
  }, {
    label: label("缩进", "Indent"),
    content: <>
      <IconButton data-testid="taoffice-word-indent-decrease" label={label("减少缩进", "Decrease indent")}
        disabled={paragraphDisabled || currentIndent <= 0}
        onClick={() => draft.edit(indentation, String(Math.max(0, currentIndent - INDENT_STEP)), String(indent))}>
        <IndentDecrease size={15} aria-hidden="true" />
      </IconButton>
      <IconButton data-testid="taoffice-word-indent-increase" label={label("增加缩进", "Increase indent")}
        disabled={paragraphDisabled || currentIndent >= MAX_PARAGRAPH_INDENT}
        onClick={() => draft.edit(indentation, String(Math.min(MAX_PARAGRAPH_INDENT, currentIndent + INDENT_STEP)), String(indent))}>
        <IndentIncrease size={15} aria-hidden="true" />
      </IconButton>
    </>,
  }] };
}
