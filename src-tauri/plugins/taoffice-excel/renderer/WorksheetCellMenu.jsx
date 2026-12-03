const { React, ui } = globalThis.__taomniHost;
const { useId, useState } = React;
const Menu = ui?.AnchoredMenu;

// Context menu for worksheet cells and ranges, sharing workbook transactions with the ribbon.
export function WorksheetCellMenu({ request, close, commands, label, platform }) {
  const [point, setPoint] = useState(null);
  const id = useId();
  const mod = platform === "macos" ? "⌘" : "Ctrl+";
  function run(action) {
    commands.focusActiveCell();
    action();
  }
  const items = [
    { label: label("复制", "Copy"), shortcut: mod + "C", disabled: commands.pending,
      testId: "taoffice-excel-context-copy", onClick: () => run(commands.copy) },
    { label: label("剪切", "Cut"), shortcut: mod + "X", disabled: !commands.canEdit,
      testId: "taoffice-excel-context-cut", onClick: () => run(commands.cut) },
    { label: label("粘贴", "Paste"), shortcut: mod + "V", disabled: !commands.canEdit,
      testId: "taoffice-excel-context-paste", onClick: () => run(commands.paste) },
    { label: "", separator: true },
    { label: label("清除内容", "Clear contents"), shortcut: "Delete", disabled: !commands.canEdit,
      testId: "taoffice-excel-context-clear", onClick: () => run(commands.clear) },
    { label: "", separator: true },
    { label: label("自动筛选", "AutoFilter"), checked: commands.filtered, disabled: !commands.canFilter,
      testId: "taoffice-excel-context-filter", onClick: () => run(commands.toggleFilter) },
    { label: label("排序…", "Sort…"), disabled: !commands.canEdit,
      testId: "taoffice-excel-context-sort", onClick: () => commands.openSort(request.trigger) },
  ];
  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? request.trigger }}
      ariaLabel={label("单元格操作", "Cell actions")} testId="taoffice-excel-cell-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") commands.focusActiveCell();
      }} />}
  </>;
}

export const worksheetMenuAvailable = Boolean(Menu);
