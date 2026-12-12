import { createContext, useContext, type ReactNode } from "react";
import type { MenuItem } from "../ContextMenu";
import { ApplicationMenuButton } from "../ui/ApplicationMenuButton";
import { useViewerLabels } from "../viewer/viewerLabels";

type MenuCommands = {
  fileItems?: MenuItem[];
  groups?: MenuItem[];
};

type WorkspaceActions = {
  attach: (node: HTMLSpanElement | null) => void;
  open: (trigger: HTMLButtonElement) => void;
  create?: (trigger: HTMLButtonElement) => void;
  busy: boolean;
  close?: () => void;
  windows: MenuItem[];
  openButton: ReactNode;
};

export const WorkspaceToolbarContext = createContext<WorkspaceActions | null>(null);

export function WorkspaceMenu({ actions, fileItems = [], groups = [] }: MenuCommands & { actions: WorkspaceActions | null }) {
  const label = useViewerLabels();
  return <ApplicationMenuButton label={label("主菜单", "Main menu")} testId="taoffice-main-menu"
    items={(opener) => {
      const create: MenuItem[] = actions?.create ? [{
        label: label("新建文件…", "New file…"), testId: "taoffice-menu-new",
        disabled: actions.busy, onClick: () => actions.create?.(opener),
      }] : [];
      const files: MenuItem[] = actions ? [...create, {
        label: label("打开文件…", "Open file…"), testId: "taoffice-menu-open",
        disabled: actions.busy, onClick: () => actions.open(opener),
      }, ...fileItems, {
        label: label("关闭文档", "Close document"), testId: "taoffice-menu-close",
        disabled: !actions.close, onClick: actions.close,
      }] : fileItems;
      return [
        ...(files.length ? [{ label: label("文件", "File"), testId: "taoffice-menu-file", children: files }] : []),
        ...groups,
        ...(actions ? [{ label: label("窗口", "Window"), testId: "taoffice-menu-window", disabled: !actions.windows.length,
          children: actions.windows }] : []),
      ];
    }} />;
}

export function WorkspaceFileSlot({ fileItems, groups, openOnly, embedded }: MenuCommands & { openOnly?: boolean; embedded?: boolean } = {}) {
  const actions = useContext(WorkspaceToolbarContext);
  if (embedded) return actions ? <span hidden ref={actions.attach} /> : null;
  if (!actions && !fileItems?.length && !groups?.length) return null;
  return <span ref={actions?.attach} className="inline-flex shrink-0 items-center gap-1">
    {!openOnly && <WorkspaceMenu actions={actions} fileItems={fileItems} groups={groups} />}
    {actions?.openButton}
  </span>;
}
