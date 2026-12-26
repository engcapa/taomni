import { Check, Copy, FolderOpen, GitBranch, Lock, Move, Plus, RefreshCw, Trash2, Unlock } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { writeText } from "../../../lib/clipboard";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import type { GitSnapshot } from "../../../lib/git";
import { notifyGitRepoChanged } from "../../../lib/gitRefresh";
import { gitListWorktrees, gitUpdateWorktree, type GitWorktree, type WorktreeAction } from "../../../lib/gitWorktrees";
import { useT } from "../../../lib/i18n";
import { ContextMenu, type MenuItem } from "../../ContextMenu";
import { Button } from "../../ui/Button";
import { IconButton } from "../../ui/IconButton";
import { WorktreeForm } from "./WorktreeForm";
import { errorMessage } from "./model";

interface Props {
  repoRoot: string;
  active: boolean;
  busy: boolean;
  branches: string[];
  refreshToken?: GitSnapshot | null;
}

interface Command extends MenuItem {
  id: string;
  onClick: () => void;
}

type Menu = { x: number; y: number; target?: GitWorktree };

export function WorktreesView({ repoRoot, active, busy, branches, refreshToken }: Props) {
  const t = useT();
  const [rows, setRows] = useState<GitWorktree[]>([]);
  const [path, setPath] = useState("");
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("");
  const [menu, setMenu] = useState<Menu | null>(null);
  const [form, setForm] = useState<GitWorktree | null | undefined>();
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [loading, setLoading] = useState(false);
  const [pending, setPending] = useState(false);
  const sequence = useRef(0);
  const restoreFocus = useRef(false);
  const list = useRef<HTMLDivElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  const disabled = busy || pending || loading;
  const visible = rows.filter(row => [row.branch, row.path, row.head, row.locked].some(
    text => text?.toLowerCase().includes(filter),
  ));
  const selected = visible.find(row => row.path === path);
  const activeIndex = Math.max(0, visible.findIndex(row => row === selected));
  const focusRow = (index: number) => list.current?.querySelectorAll("button")[index]?.focus();

  useEffect(() => {
    if (!restoreFocus.current || pending || loading) return;
    restoreFocus.current = false;
    if (active && document.activeElement === document.body) focusRow(activeIndex);
  }, [active, activeIndex, loading, pending]);

  useEffect(() => {
    const timer = window.setTimeout(() => setFilter(query.trim().toLowerCase()), 150);
    return () => window.clearTimeout(timer);
  }, [query]);

  const load = useCallback(async (previous?: GitWorktree[]) => {
    const request = ++sequence.current;
    setLoading(true);
    setError("");
    try {
      const next = await gitListWorktrees(repoRoot);
      if (request !== sequence.current) return;
      setRows(next);
      setPath(current => {
        const created = previous && next.find(item => !previous.some(old => old.path === item.path));
        if (created) return created.path;
        if (next.some(item => item.path === current)) return current;
        const index = previous?.findIndex(item => item.path === current) ?? -1;
        return next[Math.min(index, next.length - 1)]?.path ?? next.find(row => row.current)?.path ?? "";
      });
    } catch (err) {
      if (request === sequence.current) setError(errorMessage(err));
    } finally {
      if (request === sequence.current) setLoading(false);
    }
  }, [repoRoot]);

  useEffect(() => {
    if (active) void load();
    else setMenu(null);
    return () => { sequence.current++; };
  }, [active, load, refreshToken]);

  function closeForm() {
    setForm(undefined);
    setError("");
    requestAnimationFrame(() => form ? focusRow(activeIndex) : add.current?.focus());
  }

  async function execute(action: WorktreeAction) {
    if (disabled) return;
    if (action.kind === "remove") {
      const key = action.target.prunable !== null ? "prune" : "remove";
      const title = t(`worktrees.${key}Title`);
      if (!await confirmAppDialog({
        title, confirmLabel: title, danger: true,
        message: t(`worktrees.${key}Message`, { path: action.target.path }),
      })) return;
    }
    setPending(true);
    setError("");
    setMessage("");
    try {
      await gitUpdateWorktree(repoRoot, action);
      setForm(undefined);
      if (action.kind === "add" || action.kind === "move") {
        setFilter("");
        setQuery("");
      }
      restoreFocus.current = true;
      await load(rows);
      notifyGitRepoChanged(repoRoot);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setPending(false);
    }
  }

  function startForm(target: GitWorktree | null) {
    setError("");
    setMessage("");
    setForm(target);
  }

  function open(row: GitWorktree) {
    void openExplorer(row.path).catch(err => setError(errorMessage(err)));
  }

  function copy(row: GitWorktree) {
    void writeText(row.path).then(() => setMessage(t("worktrees.copied")))
      .catch(err => setError(errorMessage(err)));
  }

  function commands(row?: GitWorktree): Command[] {
    if (!row) return [];
    const missing = row.prunable !== null;
    const locked = row.locked !== null;
    const items: Command[] = [];
    if (!missing) items.push({ id: "open", label: t("worktrees.open"), icon: <FolderOpen />, onClick: () => open(row) });
    items.push({ id: "copy", label: t("worktrees.copy"), icon: <Copy />, onClick: () => copy(row) });
    if (row.main || row.bare) return items;
    if (!missing || locked) items.push({
      id: locked ? "unlock" : "lock", label: t(locked ? "worktrees.unlock" : "worktrees.lock"),
      icon: locked ? <Unlock /> : <Lock />, disabled,
      onClick: () => void execute({ kind: locked ? "unlock" : "lock", target: row }),
    });
    if (!row.current && !locked) {
      if (!missing) items.push({ id: "move", label: t("worktrees.move"), icon: <Move />, disabled,
        onClick: () => startForm(row) });
      items.push({ id: "remove", label: t(missing ? "worktrees.prune" : "worktrees.remove"),
        icon: <Trash2 />, danger: true, disabled, onClick: () => void execute({ kind: "remove", target: row }) });
    }
    return items;
  }

  function keyDown(event: KeyboardEvent<HTMLButtonElement>, row: GitWorktree, index: number) {
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    const offsets: Record<string, number> = {
      ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: visible.length - 1,
      PageUp: index - 8, PageDown: index + 8,
    };
    if (event.key in offsets) {
      const next = Math.max(0, Math.min(visible.length - 1, offsets[event.key]!));
      setPath(visible[next]!.path);
      focusRow(next);
    } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      const rect = event.currentTarget.getBoundingClientRect();
      setPath(row.path);
      setMenu({ x: rect.left, y: rect.bottom, target: row });
    } else if (event.key === "Enter" && row.prunable === null) {
      open(row);
    } else if (event.key === "Delete" || (event.metaKey && event.key === "Backspace")) {
      commands(row).find(item => item.danger && !item.disabled)?.onClick();
    } else if (event.key.toLowerCase() === "c" && (event.ctrlKey || event.metaKey) && !window.getSelection()?.toString()) {
      copy(row);
    } else if (event.key === "Escape") {
      setPath("");
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }

  const general = [
    { label: t("worktrees.add"), disabled, onClick: () => startForm(null) },
    { label: t("worktrees.refresh"), disabled, onClick: () => void load() },
  ];
  const actions = commands(menu?.target);
  const danger = actions.find(action => action.danger);

  return (
    <div data-testid="git-worktrees-view" aria-busy={pending || loading}
      className="flex h-full min-h-0 flex-col overflow-auto">
      {error && <div role="alert" className="shrink-0 select-text break-all px-2 py-1 text-ui-danger">
        {error} <Button disabled={disabled} onClick={() => void load()}>{t("worktrees.retry")}</Button>
      </div>}
      {form !== undefined ? (
        <WorktreeForm repoRoot={repoRoot} target={form} busy={disabled} branches={branches}
          submit={action => void execute(action)} cancel={closeForm} />
      ) : <>
        <div className="flex shrink-0 flex-wrap items-center gap-1 border-b border-[var(--taomni-divider)] p-1">
          <input className="taomni-input h-7 min-w-0 flex-1 basis-32" type="search" data-testid="git-worktree-search"
            value={query} aria-label={t("worktrees.search")} placeholder={t("worktrees.search")}
            onChange={event => setQuery(event.target.value)}
            onKeyDown={event => {
              if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
              if (event.key === "Enter" || event.key === "ArrowDown" || event.key === "ArrowUp") {
                const index = event.key === "ArrowUp" ? Math.max(0, activeIndex - 1)
                  : event.key === "ArrowDown" && selected ? Math.min(visible.length - 1, activeIndex + 1) : activeIndex;
                const row = visible[index];
                if (!row) return;
                event.preventDefault();
                event.stopPropagation();
                setPath(row.path);
                if (event.key === "Enter" && row.prunable === null) open(row);
              } else if (event.key === "Escape" && query) {
                event.stopPropagation();
                setQuery("");
              }
            }} />
          <Button ref={add} data-testid="git-worktree-add" disabled={disabled} onClick={general[0]!.onClick}>
            <Plus className="size-3.5" />{t("worktrees.add")}
          </Button>
          <IconButton label={t("worktrees.refresh")} className="taomni-btn h-7 w-7" data-testid="git-worktree-refresh"
            disabled={disabled} onClick={general[1]!.onClick}>
            <RefreshCw className={`size-3.5 ${pending || loading ? "animate-spin" : ""}`} />
          </IconButton>
          {commands(selected).map(item => (
            <IconButton key={item.id} data-testid={`git-worktree-${item.id}`} label={item.label}
              className="taomni-btn h-7 w-7 [&>svg]:size-3.5" data-danger={item.danger}
              disabled={item.disabled} onClick={item.onClick}>{item.icon}</IconButton>
          ))}
        </div>
        {message && <div role="status" className="px-2 py-1 text-ui-small">{message}</div>}
        <div ref={list} className="min-h-24 flex-1 overflow-auto"
          onContextMenu={event => {
            event.preventDefault();
            event.stopPropagation();
            setMenu({ x: event.clientX, y: event.clientY });
          }}>
          {visible.map((row, index) => (
            <button type="button" key={row.path} data-testid="git-worktree-row" data-path={row.path}
              data-branch={row.branch ?? ""} data-locked={row.locked !== null} data-current={row.current}
              aria-pressed={selected === row} tabIndex={activeIndex === index ? 0 : -1}
              className={`flex w-full items-start gap-2 border-b border-[var(--taomni-divider)] px-3 py-2 text-left ${selected === row
                ? "bg-[var(--taomni-selected)]" : "hover:bg-[var(--taomni-hover)]"}`}
              onClick={() => { setPath(row.path); setMessage(""); setError(""); }}
              onDoubleClick={() => { if (row.prunable === null) open(row); }}
              onKeyDown={event => keyDown(event, row, index)}
              onContextMenu={event => {
                event.preventDefault();
                event.stopPropagation();
                event.currentTarget.focus();
                setPath(row.path);
                setMenu({ x: event.clientX, y: event.clientY, target: row });
              }}>
              {selected === row ? <Check className="size-3.5 shrink-0" /> : <GitBranch className="size-3.5 shrink-0" />}
              <span className="flex min-w-0 flex-col gap-1 break-all">
                <span className="flex flex-wrap items-center gap-2 text-ui-body">
                  <strong>{row.branch ?? t(row.bare ? "worktrees.bare" : "worktrees.detached")}</strong>
                  <span className="taomni-mono text-ui-small">{row.head?.slice(0, 8)}</span>
                  {row.main && t("worktrees.main")} {row.current && t("worktrees.current")}
                  {row.locked !== null && <span>{t("worktrees.locked")} {row.locked}</span>}
                  {row.prunable !== null && <span className="text-ui-warning">{t("worktrees.prunable")} {row.prunable}</span>}
                </span>
                <span className="taomni-mono select-text text-ui-small">{row.path}</span>
              </span>
            </button>
          ))}
          {!visible.length && !loading && !error && <div className="p-3">
            {t(query ? "worktrees.noMatches" : "worktrees.empty")}
            {query && <Button onClick={() => setQuery("")}>{t("worktrees.clear")}</Button>}
          </div>}
        </div>
        {menu && active && <ContextMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)}
          items={[...actions.filter(item => !item.danger), ...general,
            ...(danger ? [{ label: "", separator: true }, danger] : [])]} />}
      </>}
    </div>
  );
}
