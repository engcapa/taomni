const { React } = globalThis.__taomniHost;
const { useId, useState } = React;

export function worksheetHeaderMenuAvailable() {
  return Boolean(globalThis.__taomniHost?.ui?.AnchoredMenu);
}

// Context menu for worksheet row headers and column headers.
export function WorksheetHeaderMenu({ request, close, commands, label, platform }) {
  const Menu = globalThis.__taomniHost?.ui?.AnchoredMenu;
  const [point, setPoint] = useState(null);
  const id = useId();
  if (!Menu || !request) return null;

  const mod = platform === "macos" ? "⌘" : "Ctrl+";
  const isRow = request.kind === "row";
  const prefix = isRow ? "taoffice-excel-row" : "taoffice-excel-col";
  const canEdit = commands.canEdit;
  const restore = () => {
    if (request.trigger?.isConnected) request.trigger.focus({ preventScroll: true });
    else commands.focusActiveCell();
  };
  const run = (action) => {
    restore();
    action();
  };

  const items = [
    {
      label: label("复制", "Copy"),
      shortcut: mod + "C",
      disabled: commands.pending,
      testId: `${prefix}-copy`,
      onClick: () => run(commands.copy),
    },
    {
      label: label("剪切", "Cut"),
      shortcut: mod + "X",
      disabled: !canEdit,
      testId: `${prefix}-cut`,
      onClick: () => run(commands.cut),
    },
    {
      label: label("粘贴", "Paste"),
      shortcut: mod + "V",
      disabled: !canEdit,
      testId: `${prefix}-paste`,
      onClick: () => run(commands.paste),
    },
    { label: "", separator: true },
    ...(isRow ? [
      {
        label: label("在上方插入行", "Insert row above"),
        disabled: !canEdit,
        testId: "taoffice-excel-row-insert-above",
        onClick: () => run(commands.insertBefore),
      },
      {
        label: label("在下方插入行", "Insert row below"),
        disabled: !canEdit,
        testId: "taoffice-excel-row-insert-below",
        onClick: () => run(commands.insertAfter),
      },
      {
        label: label("删除行", "Delete row"),
        disabled: !canEdit,
        testId: "taoffice-excel-row-delete",
        onClick: () => run(commands.remove),
      },
      { label: "", separator: true },
      {
        label: label("隐藏行", "Hide row"),
        disabled: !canEdit,
        testId: "taoffice-excel-row-hide",
        onClick: () => run(commands.hide),
      },
      {
        label: label("取消隐藏行", "Unhide rows"),
        disabled: !canEdit || !commands.canUnhide,
        testId: "taoffice-excel-row-unhide",
        onClick: () => run(commands.unhide),
      },
      {
        label: label("行高…", "Row height…"),
        disabled: !canEdit,
        testId: "taoffice-excel-row-height",
        onClick: () => commands.openSize(request.trigger),
      },
    ] : [
      {
        label: label("在左侧插入列", "Insert column left"),
        disabled: !canEdit,
        testId: "taoffice-excel-col-insert-left",
        onClick: () => run(commands.insertBefore),
      },
      {
        label: label("在右侧插入列", "Insert column right"),
        disabled: !canEdit,
        testId: "taoffice-excel-col-insert-right",
        onClick: () => run(commands.insertAfter),
      },
      {
        label: label("删除列", "Delete column"),
        disabled: !canEdit,
        testId: "taoffice-excel-col-delete",
        onClick: () => run(commands.remove),
      },
      { label: "", separator: true },
      {
        label: label("隐藏列", "Hide column"),
        disabled: !canEdit,
        testId: "taoffice-excel-col-hide",
        onClick: () => run(commands.hide),
      },
      {
        label: label("取消隐藏列", "Unhide columns"),
        disabled: !canEdit || !commands.canUnhide,
        testId: "taoffice-excel-col-unhide",
        onClick: () => run(commands.unhide),
      },
      {
        label: label("列宽…", "Column width…"),
        disabled: !canEdit,
        testId: "taoffice-excel-col-width",
        onClick: () => commands.openSize(request.trigger),
      },
    ]),
    { label: "", separator: true },
    {
      label: label("清除内容", "Clear contents"),
      shortcut: "Delete",
      disabled: !canEdit,
      testId: `${prefix}-clear`,
      onClick: () => run(commands.clear),
    },
  ];

  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? request.trigger }}
      ariaLabel={isRow ? label("行操作", "Row actions") : label("列操作", "Column actions")}
      testId="taoffice-excel-header-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") restore();
      }} />}
  </>;
}
