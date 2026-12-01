import { AlignCenter, AlignLeft, AlignRight, Baseline, ChevronDown, PaintBucket } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";

const { React, ui } = globalThis.__taomniHost;
const AnchoredMenu = ui?.AnchoredMenu;

const alignments = [
  { value: "left", zh: "左对齐", en: "Align left", Icon: AlignLeft },
  { value: "center", zh: "居中", en: "Center", Icon: AlignCenter },
  { value: "right", zh: "右对齐", en: "Align right", Icon: AlignRight },
];
const palettes = {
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

export function WorkbookAlignment({ label, state, unavailable, apply }) {
  const [focused, setFocused] = React.useState(null);
  const tabStop = focused ?? state.value ?? "left";
  return <div className="taoffice-excel-format-group" role="radiogroup" aria-label={label("水平对齐", "Horizontal alignment")}
    aria-description={state.mixed ? label("选区包含不同的对齐方式。", "The selection has mixed alignment.") : undefined}
    data-testid="taoffice-excel-alignment" data-mixed={state.mixed}
    onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) setFocused(null);
    }}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
      const buttons = [...event.currentTarget.querySelectorAll("button")];
      const index = buttons.indexOf(event.target);
      const movement = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
      const next = movement ? (index + movement + buttons.length) % buttons.length
        : event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : -1;
      if (next < 0 || index < 0) return;
      event.preventDefault();
      event.stopPropagation();
      buttons[next].focus();
      if (!unavailable) void apply(alignments[next].value);
    }}>
    {alignments.map(({ value, zh, en, Icon }) =>
      <IconButton key={value} className="taoffice-ribbon-icon" label={label(zh, en)}
        role="radio" tabIndex={tabStop === value ? 0 : -1} hint={unavailable}
        aria-disabled={!!unavailable || undefined} aria-checked={!state.mixed && state.value === value}
        data-testid={"taoffice-excel-align-" + value} onFocus={() => setFocused(value)}
        onClick={() => { if (!unavailable) void apply(value); }}>
        <Icon aria-hidden="true" />
      </IconButton>)}
  </div>;
}

export function WorkbookColorButtons({ label, field, state, lastColor, menuId, unavailable, expanded, apply, toggle }) {
  const { id, Icon, zh, en } = palettes[field];
  const title = label(zh, en);
  const mixed = state.mixed ? label("选区包含不同的颜色。", "The selection has mixed colors.") : undefined;
  return <div className="taoffice-excel-color-buttons" role="group" aria-label={title} aria-description={mixed}
    data-testid={id + "-group"} data-mixed={state.mixed}>
    <IconButton className="taoffice-ribbon-icon taoffice-excel-color-main" label={title} hint={unavailable}
      aria-disabled={!!unavailable || undefined} data-testid={id}
      onClick={() => { if (!unavailable) void apply(lastColor); }}>
      <Icon aria-hidden="true" />
      <span className="taoffice-excel-color-line" style={{ backgroundColor: lastColor }} aria-hidden="true" />
    </IconButton>
    <IconButton className="taoffice-ribbon-icon taoffice-excel-color-options"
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

export function WorkbookColorPalette({ label, request, state, choose, close }) {
  const { id, zh, en, colors, reset } = palettes[request.field];
  const anchor = React.useRef(request.opener);
  const title = label(zh, en);
  const menuId = id + "-menu";
  const items = [
    { value: null, name: label(...reset) },
    ...colors.map(([value, zhName, enName]) => ({ value, name: label(zhName, enName) })),
  ].map(({ value, name }) => ({
    label: name,
    title: value ? name + " · " + value.toUpperCase() : name,
    testId: id + "-" + (value?.slice(1) ?? "reset"),
    checked: !state.mixed && state.value === value,
    role: "menuitemradio",
    detail: value && <span className="taoffice-excel-color-swatch" style={{ backgroundColor: value }} aria-hidden="true" />,
    onClick: () => choose(request, value),
  }));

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
    className="taoffice-excel-color-menu" items={items}
    onClose={(reason) => close(reason === "escape" || reason === "action")} />;
  return <Modal title={title} testId={menuId} initialFocus="[data-excel-color-option]" returnFocus={request.opener}
    onCancel={() => close(true)} footer={<Button onClick={() => close(true)}>{label("取消", "Cancel")}</Button>}>
    {items.map((item) => <Button key={item.testId} data-testid={item.testId} data-excel-color-option=""
      onClick={() => { item.onClick(); close(true); }}>{item.detail}{item.label}</Button>)}
  </Modal>;
}

export const defaultWorkbookColors = { textColor: palettes.textColor.colors[0][0], fillColor: palettes.fillColor.colors[0][0] };
