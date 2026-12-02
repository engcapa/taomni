import { Baseline, ChevronDown } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";
import { slideColorCss } from "./slideTypography.js";

const { React, ReactDOM, ui } = globalThis.__taomniHost;
const AnchoredMenu = ui?.AnchoredMenu;
const prefix = "taoffice-ppt-font-color";
const themeColors = [
  ["bg1", "背景 1", "Background 1"], ["tx1", "文字 1", "Text 1"],
  ["bg2", "背景 2", "Background 2"], ["tx2", "文字 2", "Text 2"],
  ["accent1", "强调色 1", "Accent 1"], ["accent2", "强调色 2", "Accent 2"],
  ["accent3", "强调色 3", "Accent 3"], ["accent4", "强调色 4", "Accent 4"],
  ["accent5", "强调色 5", "Accent 5"], ["accent6", "强调色 6", "Accent 6"],
];
const standardColors = [
  ["#1F2328", "近黑", "Near black"], ["#D9363E", "红色", "Red"],
  ["#C77700", "橙色", "Orange"], ["#1F8A4C", "绿色", "Green"],
  ["#2F6FED", "蓝色", "Blue"], ["#6B3FA0", "紫色", "Purple"],
  ["#5B616B", "灰色", "Gray"], ["#FFFFFF", "白色", "White"],
];
export const defaultSlideFontColor = standardColors[0][0];
const menuTestId = prefix + "-menu";

export function SlideFontColor({ id, label, selection, enabled, typography, selectedColor, hintId,
  keepSelection, apply, lastColor, setLastColor }) {
  const anchor = React.useRef(null);
  const [request, setRequest] = React.useState(null);
  const open = Boolean(enabled && request?.selection === selection);
  const color = slideColorCss(lastColor, typography);
  const repeat = color ? lastColor : defaultSlideFontColor;
  const title = label("文字颜色", "Font color");

  const close = React.useCallback((reason) => {
    setRequest(null);
    if (reason === "escape") anchor.current?.focus({ preventScroll: true });
  }, []);

  React.useEffect(() => {
    if (request && !open) close();
  }, [request, open, close]);

  React.useEffect(() => {
    const opener = anchor.current;
    if (!open || !AnchoredMenu || !opener) return;
    const owner = opener.ownerDocument;
    const view = owner.defaultView;
    const observer = new view.IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) close();
    });
    observer.observe(opener);
    const dismissOnResize = () => close();
    const dismissOnScroll = (event) => {
      if (event.target.closest?.('[data-testid="taoffice-ppt-font-color-menu"]')) return;
      close();
    };
    view.addEventListener("resize", dismissOnResize);
    owner.addEventListener("scroll", dismissOnScroll, true);
    return () => {
      observer.disconnect();
      view.removeEventListener("resize", dismissOnResize);
      owner.removeEventListener("scroll", dismissOnScroll, true);
    };
  }, [open, close]);

  function choose(value) {
    if (!open) return;
    if (AnchoredMenu) close();
    else ReactDOM.flushSync(() => close());
    setLastColor(value);
    apply(request.selection, value);
  }

  const item = (value, name, testSuffix) => {
    const preview = slideColorCss(value, typography);
    return preview && {
      label: name,
      title: name + " · " + preview,
      testId: prefix + "-" + testSuffix,
      id: value,
      role: "menuitemradio",
      checked: selectedColor === value,
      detail: <span className="taoffice-ppt-color-swatch" style={{ backgroundColor: preview }} aria-hidden="true" />,
      onClick: () => choose(value),
    };
  };
  const theme = themeColors.map(([token, zh, en]) => item("scheme:" + token, label(zh, en), token)).filter(Boolean);
  const standard = standardColors.map(([value, zh, en]) => item(value, label(zh, en), value.slice(1).toLowerCase()));
  const items = [
    ...(theme.length ? [{ label: label("主题颜色", "Theme colors"), sectionHeader: true }, ...theme] : []),
    { label: label("标准颜色", "Standard colors"), sectionHeader: true },
    ...standard,
  ];

  return <div className="taoffice-ppt-color-buttons" role="group" aria-label={title}
    aria-description={selectedColor === "mixed" ? label("选区包含不同的颜色。", "The selection has mixed colors.") : undefined}>
    <IconButton className="taoffice-ribbon-icon taoffice-ppt-color-main" label={title}
      disabled={!enabled} aria-describedby={enabled ? undefined : hintId}
      data-testid={prefix} onPointerDown={keepSelection} onClick={() => apply(selection, repeat)}>
      <Baseline size={14} aria-hidden="true" />
      <span className="taoffice-ppt-color-line" style={{ backgroundColor: color ?? defaultSlideFontColor }} aria-hidden="true" />
    </IconButton>
    <IconButton ref={anchor} className="taoffice-ribbon-icon" label={label("文字颜色选项", "Font color options")}
      disabled={!enabled} aria-describedby={enabled ? undefined : hintId}
      data-testid={prefix + "-options"} aria-haspopup={AnchoredMenu ? "menu" : "dialog"}
      aria-expanded={open} aria-controls={AnchoredMenu && open ? id : undefined}
      data-ppt-text-popup-anchor={id}
      onClick={(event) => {
        if (open) close();
        else {
          event.currentTarget.focus({ preventScroll: true });
          setRequest({ selection });
        }
      }} onKeyDown={(event) => {
        if (event.key !== "ArrowDown" || event.nativeEvent.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        event.stopPropagation();
        if (!open) setRequest({ selection });
      }}>
      <ChevronDown size={14} aria-hidden="true" />
    </IconButton>
    {open && (AnchoredMenu ? <AnchoredMenu anchor={anchor} id={id} ariaLabel={title} testId={menuTestId}
      items={items} onClose={close} />
      : <Modal title={title} testId={menuTestId} initialFocus="[data-ppt-color-option]"
        returnFocus={anchor.current} onCancel={() => close("escape")}
        footer={<Button onClick={() => close("escape")}>{label("取消", "Cancel")}</Button>}>
        <div data-ppt-text-popup={id}>
          {[...theme, ...standard].map(({ id: value, testId, checked, label: name, detail, onClick }) =>
            <Button key={value} data-testid={testId} data-ppt-color-option="" aria-pressed={checked}
              onClick={onClick}>{name}{detail}</Button>)}
        </div>
      </Modal>)}
  </div>;
}
