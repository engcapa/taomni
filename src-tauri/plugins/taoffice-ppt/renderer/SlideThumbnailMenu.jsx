const { React, ui } = globalThis.__taomniHost;
const { useId, useState } = React;
const Menu = ui?.AnchoredMenu;

// The menu uses the shared renderer menu and the same slide transactions as the ribbon.
export function SlideThumbnailMenu({ request, close, commands, count, limit, label, platform }) {
  const [point, setPoint] = useState(null);
  const id = useId();
  const trigger = request.trigger;
  function run(type, layout) {
    trigger.focus({ preventScroll: true });
    commands.change(type, layout);
  }
  const edit = !!commands.change && !commands.busy;
  const items = [
    { label: label("新建幻灯片", "New slide"), disabled: !edit || !commands.layout || count >= limit,
      testId: "taoffice-ppt-context-new", onClick: () => run("insert", commands.layout) },
    { label: label("复制幻灯片", "Duplicate slide"), disabled: !edit || count >= limit,
      shortcut: platform === "macos" ? "⌘D" : "Ctrl+D", testId: "taoffice-ppt-context-duplicate",
      onClick: () => run("duplicate") },
    { label: label("删除幻灯片", "Delete slide"), disabled: !edit || count <= 1,
      testId: "taoffice-ppt-context-delete", onClick: () => run("delete") },
    { label: label("隐藏幻灯片", "Hide slide"), checked: commands.hidden, disabled: !commands.toggleHidden,
      testId: "taoffice-ppt-context-hide", onClick: () => {
        trigger.focus({ preventScroll: true });
        commands.toggleHidden();
      } },
    { label: "", separator: true },
    { label: label("版式…", "Layout…"), disabled: !commands.openLayout || commands.busy,
      testId: "taoffice-ppt-context-layout", onClick: () => commands.openLayout(trigger) },
  ];
  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? trigger }}
      ariaLabel={label("幻灯片操作", "Slide actions")} testId="taoffice-ppt-thumbnail-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape" && trigger.isConnected) trigger.focus({ preventScroll: true });
      }} />}
  </>;
}

export const thumbnailMenuAvailable = Boolean(Menu);
