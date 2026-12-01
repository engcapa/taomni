import { useId, useRef, useState } from "react";
import { Files } from "lucide-react";
import { officeWorkspaces, type DocumentWorkspace } from "../../lib/documentWorkspaces";
import { useAppStore } from "../../stores/appStore";
import { ContextMenu, type ContextMenuCloseReason } from "../ContextMenu";
import { ToolWindowRailButton } from "../editor/workspace/panels/ToolWindowRail";

export function OfficeWorkspaceDrawer({ showNames }: { showNames: boolean }) {
  const [position, setPosition] = useState<{ x: number; y: number }>();
  const menuId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const active = useAppStore((state) => state.activeSideTab);

  function close(reason?: ContextMenuCloseReason) {
    setPosition(undefined);
    if (reason !== "outside") trigger.current?.focus();
  }

  function choose(workspace: DocumentWorkspace) {
    close();
    useAppStore.getState().setActiveSideTab(workspace);
  }

  return <>
    <ToolWindowRailButton item={{
      id: "taoffice",
      label: "TaOffice",
      icon: <Files />,
      testId: "side-tab-taoffice",
      active: officeWorkspaces.some(([workspace]) => workspace === active) || !!position,
      onSelect: () => {},
    }} showNames={showNames} buttonRef={trigger} menuId={menuId} expanded={!!position}
      onClick={(event) => {
        if (position) close();
        else {
          const bounds = event.currentTarget.getBoundingClientRect();
          setPosition({ x: bounds.right + 4, y: bounds.top });
        }
      }} />
    {position && <ContextMenu {...position} onClose={close} id={menuId} testId="taoffice-workspace-drawer"
      ariaLabel="TaOffice" autoFocus rovingFocus closeOnTab dismissOnFocusOut anchorRef={trigger}
      items={officeWorkspaces.map(([workspace, label]) => ({
        label, testId: `taoffice-workspace-${workspace.slice("taoffice-".length)}`, onClick: () => choose(workspace),
      }))} />}
  </>;
}
