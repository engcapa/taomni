import {
  AlignCenter, AlignLeft, AlignRight, AlignVerticalJustifyCenter, AlignVerticalJustifyEnd, AlignVerticalJustifyStart,
  Baseline, Bold, ChevronDown, DecimalsArrowLeft, DecimalsArrowRight, Grid3x3, Italic, List, PaintBucket, PanelBottom, Pipette,
  Square, SquareDashed, Strikethrough, TableCellsMerge, Underline, WrapText,
} from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { ModuleActionMenu } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { workbookBorderLineStrokes } from "./workbookStyles.js";

const { React, ui } = globalThis.__taomniHost;
const AnchoredMenu = ui?.AnchoredMenu;

const horizontalAlignments = [
  { value: "left", zh: "左对齐", en: "Align left", Icon: AlignLeft },
  { value: "center", zh: "居中", en: "Center", Icon: AlignCenter },
  { value: "right", zh: "右对齐", en: "Align right", Icon: AlignRight },
];
const verticalAlignments = [
  { value: "top", zh: "顶端对齐", en: "Top align", Icon: AlignVerticalJustifyStart },
  { value: "middle", zh: "垂直居中", en: "Middle align", Icon: AlignVerticalJustifyCenter },
  { value: "bottom", zh: "底端对齐", en: "Bottom align", Icon: AlignVerticalJustifyEnd },
];
const fontFamilies = ["Calibri", "Aptos", "Cambria", "Arial", "Times New Roman", "Courier New", "Microsoft YaHei", "SimSun", "KaiTi"];
const fontSizes = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36];
const chineseFontNames = { "Microsoft YaHei": "微软雅黑", "SimSun": "宋体", "KaiTi": "楷体" };
const fontToggles = [
  { field: "bold", chord: "B", zh: "加粗", en: "Bold", Icon: Bold },
  { field: "italic", chord: "I", zh: "斜体", en: "Italic", Icon: Italic },
  { field: "underline", chord: "U", zh: "下划线", en: "Underline", Icon: Underline },
  { field: "strikethrough", zh: "删除线", en: "Strikethrough", Icon: Strikethrough },
];
const borderChoices = [
  { value: "all", zh: "所有边框", en: "All borders", Icon: Grid3x3 },
  { value: "outer", zh: "外侧边框", en: "Outside borders", Icon: Square },
  { value: "bottom", zh: "下边框", en: "Bottom border", Icon: PanelBottom },
  { value: "none", zh: "无边框", en: "No border", Icon: SquareDashed },
];
const borderLineStyles = [
  ["solid", "细实线", "Thin solid"], ["dashed", "虚线", "Dashed"],
  ["dotted", "点线", "Dotted"], ["double", "双线", "Double"],
];
const palettes = {
  border: {
    id: "taoffice-excel-borders", zh: "边框", en: "Borders",
  },
  textColor: {
    id: "taoffice-excel-font-color", Icon: Baseline, zh: "字体颜色", en: "Font color",
    reset: ["自动", "Automatic"],
    colors: [
      ["#1f2328", "近黑", "Near black"], ["#d9363e", "红色", "Red"],
      ["#c77700", "橙色", "Orange"], ["#1f8a4c", "绿色", "Green"],
      ["#2f6fed", "蓝色", "Blue"], ["#6b3fa0", "紫色", "Purple"],
      ["#5b616b", "灰色", "Gray"], ["#ffffff", "白色", "White"],
    ],
  },
  fillColor: {
    id: "taoffice-excel-fill-color", Icon: PaintBucket, zh: "填充颜色", en: "Fill color",
    reset: ["无填充颜色", "No fill"],
    colors: [
      ["#ffe27a", "浅黄", "Light yellow"], ["#ffd6a5", "浅橙", "Light orange"],
      ["#b9fbc0", "浅绿", "Light green"], ["#a0c4ff", "浅蓝", "Light blue"],
      ["#ffadad", "浅红", "Light red"], ["#d0bfff", "淡紫", "Lavender"],
      ["#eef2fb", "淡蓝灰", "Pale blue gray"],
    ],
  },
};

function fontSelect(field, title, state, presets, testId, unavailable, apply, label, optionLabel = String) {
  const current = state.mixed || state.value == null ? "" : state.value;
  const choices = current !== "" && !presets.includes(current) ? [current, ...presets] : presets;
  return <select className="taomni-input" data-testid={testId} value={current}
    aria-label={title} disabled={!!unavailable} title={unavailable || title}
    onChange={(event) => {
      if (unavailable) return;
      const value = field === "fontSize" ? Number(event.target.value) : event.target.value;
      void apply(field, value);
    }}>
    <option disabled value="">{state.mixed ? label("混合", "Mixed") : ""}</option>
    {choices.map((choice) => <option key={choice} value={choice}>{optionLabel(choice)}</option>)}
  </select>;
}

export function WorkbookFontControls({ label, platform, state, unavailable, apply, children }) {
  const prefix = platform === "macos" ? "⌘" : "Ctrl+";
  const keyPrefix = platform === "macos" ? "Meta+" : "Control+";
  return <div className="taoffice-excel-font">
    <div className="taoffice-excel-font-row">
      {fontSelect("fontFamily", label("字体名称", "Font name"), state.fontFamily, fontFamilies, "taoffice-excel-font-family",
        unavailable, apply, label, (name) => label(Object.hasOwn(chineseFontNames, name) ? chineseFontNames[name] : name, name))}
      {fontSelect("fontSize", label("字号", "Font size"), state.fontSize, fontSizes, "taoffice-excel-font-size",
        unavailable, apply, label)}
    </div>
    <div className="taoffice-excel-font-row taoffice-excel-format-group">
      {fontToggles.map(({ field, chord, zh, en, Icon }) => {
        const title = label(zh, en);
        const pressed = state[field].mixed ? "mixed" : Boolean(state[field].value);
        return <IconButton key={field} className="taoffice-ribbon-icon" label={title}
          hint={unavailable || (chord ? `${title} (${prefix}${chord})` : title)}
          aria-keyshortcuts={chord ? keyPrefix + chord : undefined}
          aria-disabled={!!unavailable || undefined} aria-pressed={pressed}
          data-testid={`taoffice-excel-${field}`} data-mixed={state[field].mixed}
          onClick={() => { if (!unavailable) void apply(field, !state[field].value); }}>
          <Icon size={15} aria-hidden="true" />
        </IconButton>;
      })}
      {children}
    </div>
  </div>;
}

function AlignmentAxis({ label, title, field, choices, testId, state, unavailable, apply, fallback }) {
  const [focused, setFocused] = React.useState(null);
  const tabStop = focused ?? (choices.some(({ value }) => value === state.value) ? state.value : fallback);
  return <div className="taoffice-excel-format-group" role="radiogroup" aria-label={title}
    aria-description={state.mixed ? label("选区包含不同的对齐方式。", "The selection has mixed alignment.") : undefined}
    data-testid={testId} data-mixed={state.mixed}
    onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) setFocused(null);
    }}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      const buttons = [...event.currentTarget.querySelectorAll("button")];
      const index = buttons.indexOf(event.target);
      const movement = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[event.key];
      const next = movement ? (index + movement + buttons.length) % buttons.length
        : event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : -1;
      if (next < 0 || index < 0) return;
      event.preventDefault();
      event.stopPropagation();
      buttons[next].focus();
      if (!unavailable) void apply(field, choices[next].value);
    }}>
    {choices.map(({ value, zh, en, Icon }) =>
      <IconButton key={value} className="taoffice-ribbon-icon" label={label(zh, en)}
        role="radio" tabIndex={tabStop === value ? 0 : -1} hint={unavailable || label(zh, en)}
        aria-disabled={!!unavailable || undefined} aria-checked={!state.mixed && state.value === value}
        data-testid={"taoffice-excel-align-" + value} onFocus={() => setFocused(value)}
        onClick={() => { if (!unavailable) void apply(field, value); }}>
        <Icon aria-hidden="true" />
      </IconButton>)}
  </div>;
}

export function WorkbookAlignment({ label, state, unavailable, apply, merged, onMerge, mergeItems }) {
  const wrapped = state.textWrapping.mixed ? "mixed" : state.textWrapping.value === "wrap";
  const wrapTitle = label("自动换行", "Wrap text");
  const mergeTitle = merged ? label("取消合并单元格", "Unmerge cells") : label("合并居中", "Merge and center");
  return <div className="taoffice-excel-ribbon-stack">
    <div className="taoffice-excel-format-group">
      <AlignmentAxis label={label} title={label("垂直对齐", "Vertical alignment")} field="verticalAlignment"
        choices={verticalAlignments} testId="taoffice-excel-vertical-alignment" fallback="bottom"
        state={state.verticalAlignment} unavailable={unavailable} apply={apply} />
      <IconButton className="taoffice-ribbon-icon" label={wrapTitle} hint={unavailable || wrapTitle}
        aria-disabled={!!unavailable || undefined} aria-pressed={wrapped}
        data-testid="taoffice-excel-wrap-text" data-mixed={state.textWrapping.mixed}
        onClick={() => { if (!unavailable) void apply("textWrapping", state.textWrapping.value === "wrap" ? "overflow" : "wrap"); }}>
        <WrapText size={15} aria-hidden="true" />
      </IconButton>
      <div className="taoffice-excel-style-buttons" role="group" aria-label={label("合并", "Merge")}>
        <IconButton className="taoffice-ribbon-icon" label={mergeTitle} hint={unavailable || mergeTitle}
          aria-disabled={!!unavailable || undefined} aria-pressed={merged}
          data-testid="taoffice-excel-merge" onClick={() => { if (!unavailable) onMerge(); }}>
          <TableCellsMerge size={15} aria-hidden="true" />
        </IconButton>
        <ModuleActionMenu label={label("合并选项", "Merge options")} closeLabel={label("关闭", "Close")}
          testId="taoffice-excel-merge-options" items={mergeItems}>
          <ChevronDown size={12} aria-hidden="true" />
        </ModuleActionMenu>
      </div>
    </div>
    <AlignmentAxis label={label} title={label("水平对齐", "Horizontal alignment")} field="horizontalAlignment"
      choices={horizontalAlignments} testId="taoffice-excel-alignment" fallback="left"
      state={state.horizontalAlignment} unavailable={unavailable} apply={apply} />
  </div>;
}

export function WorkbookDecimalButtons({ label, unavailable, onChange }) {
  return <div className="taoffice-excel-format-group" role="group" aria-label={label("小数位数", "Decimal places")}>
    {[["increase", "increaseDecimal", "增加小数位数", "Increase decimal places", DecimalsArrowRight],
      ["decrease", "decreaseDecimal", "减少小数位数", "Decrease decimal places", DecimalsArrowLeft]].map(([id, format, zh, en, Icon]) => (
      <IconButton key={format} className="taoffice-ribbon-icon" label={label(zh, en)} hint={unavailable || label(zh, en)}
        aria-disabled={!!unavailable || undefined}
        data-testid={`taoffice-excel-decimal-${id}`}
        onClick={() => { if (!unavailable) onChange(format); }}>
        <Icon size={15} aria-hidden="true" />
      </IconButton>))}
  </div>;
}

export function WorkbookStyleButtons({ label, field, state, lastValue, menuId, unavailable, expanded, apply, toggle }) {
  const { id, Icon: colorIcon, zh, en } = palettes[field];
  const preset = field === "border" ? borderChoices.find(({ value }) => value === lastValue) : null;
  const Icon = preset?.Icon ?? colorIcon;
  const title = label(zh, en);
  const mainTitle = preset ? label(preset.zh, preset.en) : title;
  const mixed = state?.mixed ? label("选区包含不同的颜色。", "The selection has mixed colors.") : undefined;
  return <div className="taoffice-excel-style-buttons" role="group" aria-label={title} aria-description={mixed}
    data-testid={field === "border" ? undefined : id + "-group"} data-mixed={state?.mixed}>
    <IconButton className={"taoffice-ribbon-icon" + (preset ? "" : " taoffice-excel-color-main")} label={mainTitle} hint={unavailable}
      aria-disabled={!!unavailable || undefined} data-testid={id}
      onClick={() => { if (!unavailable) void apply(lastValue); }}>
      <Icon aria-hidden="true" />
      {!preset && <span className="taoffice-excel-color-line" style={{ backgroundColor: lastValue }} aria-hidden="true" />}
    </IconButton>
    <IconButton className="taoffice-ribbon-icon taoffice-excel-style-options"
      label={label(zh + "选项", en + " options")} hint={unavailable} data-testid={id + "-options"}
      aria-haspopup={AnchoredMenu ? "menu" : "dialog"} aria-expanded={expanded}
      aria-controls={expanded && AnchoredMenu ? menuId : undefined} aria-disabled={!!unavailable || undefined}
      onClick={(event) => { if (!unavailable) toggle(event.currentTarget); }}
      onKeyDown={(event) => {
        if (event.key !== "ArrowDown" || event.nativeEvent.isComposing || event.keyCode === 229 || unavailable) return;
        event.preventDefault();
        if (!expanded) toggle(event.currentTarget);
      }}>
      <ChevronDown aria-hidden="true" />
    </IconButton>
  </div>;
}

function borderMenuItems(label, choosePreset, borderLine, changeBorderLine) {
  const id = palettes.border.id;
  const presets = borderChoices.map(({ value, zh, en, Icon }) => ({
    label: label(zh, en), testId: `${id}-${value}`, icon: <Icon size={15} aria-hidden="true" />,
    onClick: () => choosePreset(value),
  }));
  const colors = [[null, "自动", "Automatic"], ...palettes.textColor.colors];
  return [...presets, { separator: true, label: "" }, {
    label: label("线条颜色", "Line color"), testId: `${id}-line-color`, icon: <Pipette size={15} aria-hidden="true" />,
    children: colors.map(([color, zh, en]) => ({
      label: label(zh, en), testId: `${id}-line-color-${color?.slice(1) ?? "automatic"}`,
      role: "menuitemradio", checked: borderLine.color === color,
      detail: <span className="taoffice-excel-color-swatch" style={{ backgroundColor: color ?? "var(--taomni-text)" }} aria-hidden="true" />,
      onClick: () => changeBorderLine({ color }),
    })),
  }, {
    label: label("线条样式", "Line style"), testId: `${id}-line-style`, icon: <List size={15} aria-hidden="true" />,
    children: borderLineStyles.map(([style, zh, en]) => ({
      label: label(zh, en), testId: `${id}-line-style-${style}`,
      role: "menuitemradio", checked: borderLine.style === style,
      detail: <span className="taoffice-excel-border-line-sample"
        style={{ borderBottom: `${workbookBorderLineStrokes[style]} ${borderLine.color ?? "var(--taomni-text)"}` }}
        aria-hidden="true" />,
      onClick: () => changeBorderLine({ style }),
    })),
  }];
}

function colorMenuItems(label, field, state, choose) {
  const { id, colors, reset } = palettes[field];
  return [
    { value: null, name: label(...reset) },
    ...colors.map(([value, zhName, enName]) => ({ value, name: label(zhName, enName) })),
  ].map(({ value, name }) => ({
    label: name,
    title: value ? name + " · " + value.toUpperCase() : name,
    testId: id + "-" + (value?.slice(1) ?? "reset"),
    checked: !state.mixed && state.value === value,
    role: "menuitemradio",
    detail: value && <span className="taoffice-excel-color-swatch" style={{ backgroundColor: value }} aria-hidden="true" />,
    onClick: () => choose(value),
  }));
}

export function WorkbookStyleMenu({ label, request, state, choose, close, borderLine, changeBorderLine }) {
  const { id, zh, en } = palettes[request.field];
  const anchor = React.useRef(request.opener);
  const title = label(zh, en);
  const menuId = id + "-menu";
  const chooseStyle = (value) => choose(request, value);
  const items = request.field === "border" ? borderMenuItems(label, chooseStyle, borderLine, changeBorderLine)
    : colorMenuItems(label, request.field, state, chooseStyle);

  React.useEffect(() => {
    const owner = request.opener.ownerDocument;
    const view = owner.defaultView;
    const leave = (event) => {
      if (event.target instanceof view.Element && event.target.closest('[role="menu"]')) return;
      close(false);
    };
    view.addEventListener("resize", leave);
    owner.addEventListener("scroll", leave, true);
    return () => {
      view.removeEventListener("resize", leave);
      owner.removeEventListener("scroll", leave, true);
    };
  }, [request, close]);

  if (AnchoredMenu) return <AnchoredMenu anchor={anchor} id={request.menuId} ariaLabel={title} testId={menuId}
    className="taoffice-excel-style-menu" items={items}
    onClose={(reason) => close(reason === "escape" || reason === "action")} />;
  const choice = (item) => <Button key={item.testId} data-testid={item.testId} data-excel-style-option=""
    aria-pressed={item.checked} onClick={() => { item.onClick(); close(true); }}>{item.icon}{item.detail}{item.label}</Button>;
  return <Modal title={title} testId={menuId} initialFocus="[data-excel-style-option]" returnFocus={request.opener}
    onCancel={() => close(true)} footer={<Button onClick={() => close(true)}>{label("取消", "Cancel")}</Button>}>
    {items.filter((item) => !item.separator).map((item) => item.children
      ? <fieldset key={item.testId}><legend>{item.label}</legend>{item.children.map(choice)}</fieldset> : choice(item))}
  </Modal>;
}

export const defaultWorkbookStyleActions = {
  textColor: palettes.textColor.colors[0][0], fillColor: palettes.fillColor.colors[0][0], border: "all",
};
