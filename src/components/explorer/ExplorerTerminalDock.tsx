import { useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ChevronDown, Terminal } from "lucide-react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { loadResizableLayout, saveResizableLayout } from "../../lib/resizableLayout";
import { useMainRailHostStore } from "../../stores/mainRailHostStore";
import { TerminalDockPanel, type TerminalDockHandle } from "../editor/workspace/panels/TerminalDockPanel";
import { useToolWindowStripeStore } from "../editor/workspace/toolWindowStripeStore";
import { ToolWindowRailButton } from "../editor/workspace/panels/ToolWindowRail";
import { IconButton } from "../ui/IconButton";
import { useExplorerLabels } from "./explorerLabels";

export function ExplorerTerminalDock({ instance, visible, cwd, children }: {
  instance: string;
  visible: boolean;
  cwd: string;
  children: (openAt: (path: string) => void) => ReactNode;
}) {
  const label = useExplorerLabels();
  const rail = useMainRailHostStore((state) => state.host);
  const showNames = useToolWindowStripeStore((state) => state.settings.showNames);
  const button = useRef<HTMLButtonElement>(null);
  const dock = useRef<TerminalDockHandle>(null);
  const [initialPath, setInitialPath] = useState("");
  const [open, setOpen] = useState(false);
  const [layout] = useState(() => loadResizableLayout("explorer-terminal", ["directory", "localTerminal"]));
  const openAt = (path: string) => {
    if (!path) return;
    if (dock.current) dock.current.openAt(path);
    else setInitialPath(path);
    setOpen(true);
  };
  const toggle = <ToolWindowRailButton buttonRef={button} showNames={showNames} item={{
    id: "explorer-terminal", testId: "explorer-cmd-local-terminal",
    label: label("本地终端", "Local terminal"), icon: <Terminal />, active: open,
    disabled: !initialPath && !cwd,
    disabledReason: label("请先打开文件或目录", "Open a file or folder first"),
    onSelect: () => initialPath ? setOpen(!open) : openAt(cwd),
  }} />;
  return <>
    {visible && (rail ? createPortal(toggle, rail) : toggle)}
    <Group orientation="vertical" className="ex-terminal-group h-full min-h-0" defaultLayout={layout}
      onLayoutChanged={(next) => {
        if (open && next.localTerminal != null) saveResizableLayout("explorer-terminal")(next);
      }}>
      <Panel id="directory" minSize="20%" style={{ overflow: "hidden" }}>
        <div className="relative h-full min-h-0">{children(openAt)}</div>
      </Panel>
      {initialPath && <>
        <Separator data-explorer-terminal-resize="true" className="ex-terminal-resize"
          aria-label={label("调整本地终端高度", "Resize local terminal")} disabled={!open} hidden={!open} />
        <Panel id="localTerminal" defaultSize="36%" minSize="20%" hidden={!open}>
          <div data-testid="explorer-terminal-dock" className="h-full min-h-0" onKeyDown={(event) => event.stopPropagation()}>
            <TerminalDockPanel ref={dock} workspaceInstanceId={instance} roots={[]} defaultCwd={initialPath}
              active={visible && open} hideGitSidebar actions={
                <IconButton type="button" data-testid="explorer-terminal-hide"
                  label={label("收起本地终端", "Hide local terminal")}
                  className="taomni-platform-toolbar-button shrink-0"
                  onClick={() => { setOpen(false); button.current?.focus(); }}>
                  <ChevronDown className="size-3.5" />
                </IconButton>
              } />
          </div>
        </Panel>
      </>}
    </Group>
  </>;
}
