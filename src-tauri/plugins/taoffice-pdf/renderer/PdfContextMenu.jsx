const { React } = globalThis.__taomniHost;
const { useId, useState } = React;

export function pdfContextMenuAvailable() {
  return Boolean(globalThis.__taomniHost?.ui?.AnchoredMenu);
}

// Context menu for PDF selected text, page surface, and page thumbnails.
export function PdfContextMenu({ request, close, commands, label, platform }) {
  const Menu = globalThis.__taomniHost?.ui?.AnchoredMenu;
  const [point, setPoint] = useState(null);
  const id = useId();
  if (!Menu || !request) return null;

  const mod = platform === "macos" ? "⌘" : "Ctrl+";
  const trigger = request.trigger;
  const restore = () => {
    if (trigger?.isConnected) trigger.focus({ preventScroll: true });
  };

  let items;
  let ariaLabel;
  if (request.kind === "text") {
    const canMark = commands.canAnnotate && !commands.saving;
    ariaLabel = label("所选文字操作", "Selected text actions");
    items = [
      {
        label: label("复制", "Copy"),
        shortcut: mod + "C",
        testId: "taoffice-pdf-context-copy",
        disabled: !request.text,
        onClick: () => { commands.copy(request.text); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("高亮", "Highlight"),
        testId: "taoffice-pdf-context-highlight",
        disabled: !canMark,
        onClick: () => { commands.mark("highlight"); restore(); },
      },
      {
        label: label("下划线", "Underline"),
        testId: "taoffice-pdf-context-underline",
        disabled: !canMark,
        onClick: () => { commands.mark("underline"); restore(); },
      },
      {
        label: label("删除线", "Strikethrough"),
        testId: "taoffice-pdf-context-strikeout",
        disabled: !canMark,
        onClick: () => { commands.mark("strikeout"); restore(); },
      },
    ];
  } else if (request.kind === "thumbnail") {
    const locked = commands.saving || !commands.canAssemble;
    ariaLabel = label("页面缩略图操作", "Page thumbnail actions");
    items = [
      {
        label: label("向右旋转页面", "Rotate page right"),
        testId: "taoffice-pdf-thumb-rotate-right",
        disabled: locked,
        onClick: () => { commands.pageAction(request.sourceNumber, "rotate"); restore(); },
      },
      {
        label: label("向左旋转页面", "Rotate page left"),
        testId: "taoffice-pdf-thumb-rotate-left",
        disabled: locked,
        onClick: () => { commands.pageAction(request.sourceNumber, "rotate-ccw"); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("上移页面", "Move page earlier"),
        testId: "taoffice-pdf-thumb-move-earlier",
        disabled: locked || request.position <= 1,
        onClick: () => { commands.pageAction(request.sourceNumber, "earlier"); restore(); },
      },
      {
        label: label("下移页面", "Move page later"),
        testId: "taoffice-pdf-thumb-move-later",
        disabled: locked || request.position >= commands.pageCount,
        onClick: () => { commands.pageAction(request.sourceNumber, "later"); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("删除页面", "Delete page"),
        testId: "taoffice-pdf-thumb-delete",
        disabled: locked || commands.pageCount <= 1,
        onClick: () => { commands.pageAction(request.sourceNumber, "remove"); restore(); },
      },
    ];
  } else {
    ariaLabel = label("页面操作", "Page actions");
    items = [
      {
        label: label("向右旋转 90°", "Rotate right"),
        testId: "taoffice-pdf-context-rotate-right",
        onClick: () => { commands.rotateView(90); restore(); },
      },
      {
        label: label("向左旋转 90°", "Rotate left"),
        testId: "taoffice-pdf-context-rotate-left",
        onClick: () => { commands.rotateView(270); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("选择文本", "Select text"),
        role: "menuitemradio",
        checked: commands.readingTool === "select",
        testId: "taoffice-pdf-context-select-tool",
        onClick: () => { commands.selectReadingTool("select"); restore(); },
      },
      {
        label: label("手型工具", "Hand tool"),
        role: "menuitemradio",
        checked: commands.readingTool === "hand",
        testId: "taoffice-pdf-context-hand-tool",
        onClick: () => { commands.selectReadingTool("hand"); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("适应宽度", "Fit width"),
        checked: commands.fitWidth,
        testId: "taoffice-pdf-context-fit",
        onClick: () => { commands.setFitWidth(); restore(); },
      },
      {
        label: label("查找文字…", "Find text…"),
        shortcut: mod + "F",
        testId: "taoffice-pdf-context-find",
        onClick: () => commands.openSearch(trigger),
      },
      {
        label: commands.navOpen ? label("隐藏导航窗格", "Hide navigation pane") : label("显示导航窗格", "Show navigation pane"),
        testId: "taoffice-pdf-context-toggle-nav",
        onClick: () => { commands.toggleNav(trigger); restore(); },
      },
    ];
  }

  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? trigger }}
      ariaLabel={ariaLabel} testId="taoffice-pdf-context-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") restore();
      }} />}
  </>;
}
