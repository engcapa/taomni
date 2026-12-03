const { React } = globalThis.__taomniHost;
const { useId, useState } = React;

export function worksheetTabMenuAvailable() {
  return Boolean(globalThis.__taomniHost?.ui?.AnchoredMenu);
}

// Context menu for worksheet tabs at the bottom of the workbook.
export function WorksheetTabMenu({ request, close, commands, label }) {
  const Menu = globalThis.__taomniHost?.ui?.AnchoredMenu;
  const [point, setPoint] = useState(null);
  const id = useId();
  if (!Menu || !request) return null;

  const { index, count, editable, trigger } = request;
  const canMutate = commands.canEdit;
  const restore = () => {
    if (trigger?.isConnected) trigger.focus({ preventScroll: true });
  };
  const items = [
    {
      label: label("插入工作表", "Insert worksheet"),
      disabled: !canMutate,
      testId: "taoffice-excel-sheet-insert",
      onClick: () => { restore(); commands.insert(index + 1); },
    },
    {
      label: label("重命名…", "Rename…"),
      disabled: !canMutate,
      testId: "taoffice-excel-sheet-rename",
      onClick: () => commands.openRename(index, trigger),
    },
    {
      label: label("删除工作表", "Delete worksheet"),
      disabled: !canMutate || !editable || count <= 1,
      testId: "taoffice-excel-sheet-delete",
      onClick: () => { restore(); commands.remove(index); },
    },
    { label: "", separator: true },
    {
      label: label("左移工作表", "Move left"),
      disabled: !canMutate || index <= 0,
      testId: "taoffice-excel-sheet-move-left",
      onClick: () => { restore(); commands.move(index, index - 1); },
    },
    {
      label: label("右移工作表", "Move right"),
      disabled: !canMutate || index >= count - 1,
      testId: "taoffice-excel-sheet-move-right",
      onClick: () => { restore(); commands.move(index, index + 1); },
    },
  ];

  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? trigger }}
      ariaLabel={label("工作表操作", "Worksheet actions")} testId="taoffice-excel-sheet-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") restore();
      }} />}
  </>;
}
