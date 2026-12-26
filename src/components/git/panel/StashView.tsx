import { Group as PanelGroup,Panel,Separator as PanelResizeHandle } from "react-resizable-panels";
import { type GitSnapshot,type GitStashEntry } from "../../../lib/git";
import { EmptyState,DiffPane } from "./controls";


export function StashView({
  compact,
  snapshot,
  selected,
  setSelected,
  diff,
  diffLoading,
  busy,
  includeUntracked,
  setIncludeUntracked,
  onSave,
  onApply,
  onPop,
  onDrop,
}: {
  compact?: boolean;
  snapshot: GitSnapshot|null;
  selected: GitStashEntry|null;
  setSelected: (stash: GitStashEntry) => void;
  diff: string;
  diffLoading: boolean;
  busy: boolean;
  includeUntracked: boolean;
  setIncludeUntracked: (value: boolean) => void;
  onSave: () => void;
  onApply: () => void;
  onPop: () => void;
  onDrop: () => void;
}) {
  const stashes=snapshot?.stashes??[];
  return (
    <PanelGroup orientation={compact ? "vertical" : "horizontal"} id="git-stash-layout">
      <Panel id="stash-list" defaultSize="34%" minSize="24%" className="min-w-0 min-h-0 flex flex-col border-r border-[var(--taomni-divider)]">
        <div className="min-h-9 py-1 shrink-0 flex flex-wrap items-center gap-2 px-2 border-b border-[var(--taomni-divider)]">
          <button className="taomni-btn h-7 px-2" type="button" disabled={busy} onClick={onSave}>Stash</button>
          <label className="flex items-center gap-1 text-ui-body">
            <input type="checkbox" checked={includeUntracked} onChange={(event) => setIncludeUntracked(event.target.checked)} />
            Include untracked
          </label>
        </div>
        <div className="flex-1 min-h-0 overflow-auto">
          {stashes.length===0? <EmptyState title="No stashes" />:stashes.map((stash) => (
            <button
              key={stash.selector}
              type="button"
              className={`w-full px-3 py-2 text-left border-b border-[var(--taomni-divider)] hover:bg-[var(--taomni-hover)] ${selected?.selector===stash.selector? "bg-[var(--taomni-hover)]":""}`}
              onClick={() => setSelected(stash)}
            >
              <div className="taomni-mono text-ui-small text-[var(--taomni-accent)]">{stash.selector}</div>
              <div className="text-ui-body truncate">{stash.message}</div>
              <div className="text-ui-small text-[var(--taomni-text-muted)]">{stash.date}</div>
            </button>
          ))}
        </div>
      </Panel>
      <PanelResizeHandle className={`${compact ? "h-1 cursor-row-resize" : "w-[3px] cursor-col-resize"} bg-[var(--taomni-divider)] hover:bg-[var(--taomni-accent)]`} />
      <Panel id="stash-diff" defaultSize="66%" minSize="35%" className="min-w-0 min-h-0 flex flex-col">
        <div className="min-h-9 py-1 shrink-0 flex flex-wrap items-center gap-1 px-2 border-b border-[var(--taomni-divider)]">
          <span className="font-semibold text-ui-body truncate">{selected?.selector??"Stash"}</span>
          <div className="flex-1" />
          <button className="taomni-btn h-7 px-2" type="button" disabled={busy||!selected} onClick={onApply}>Apply</button>
          <button className="taomni-btn h-7 px-2" type="button" disabled={busy||!selected} onClick={onPop}>Pop</button>
          <button className="taomni-btn h-7 px-2 text-ui-danger" type="button" disabled={busy||!selected} onClick={onDrop}>Drop</button>
        </div>
        <DiffPane diff={diff} loading={diffLoading} />
      </Panel>
    </PanelGroup>
  );
}
