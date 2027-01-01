import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Ellipsis, File, FileQuestion, Folder, Link } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { Button } from "../../ui/Button";
import { IconButton } from "../../ui/IconButton";
import { useContextMenu, type MenuItem } from "../../ContextMenu";
import { useViewerLabels } from "../../viewer/viewerLabels";
import { useT } from "../../../lib/i18n";
import { WEB_LINK_MENU_TEST_IDS } from "../../../lib/webLinks/openWebLink";
import { basename, parentPath } from "../../../lib/sftp";
import { copyValue, useViewportTargets, type LinkSnapshot } from "./useViewportTargets";
import type { ViewportTarget } from "./viewportTargetParser";
export type { LinkSnapshot } from "./useViewportTargets";

const kinds = ["file", "directory", "path", "url"] as const;
type Filter = "all" | typeof kinds[number];
const icons = { file: File, directory: Folder, url: Link, path: FileQuestion };

function shorten(value: string) {
  return value.length > 72 ? value.slice(0, 32) + "…" + value.slice(-38) : value;
}

export function ViewportLinksDialog({ snapshot, close }: { snapshot: LinkSnapshot; close: () => void }) {
  const label = useViewerLabels();
  const t = useT();
  const { links, open, copy, errors, status, busy, cancel } = useViewportTargets(snapshot, close);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [selection, select] = useState("");
  const [expanded, expand] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const restore = useRef<HTMLElement | null>(null);
  const menu = useContextMenu({ onClose(reason) {
    if (reason !== "outside") restore.current?.focus({ preventScroll: true });
  } });
  const labels = {
    all: label("全部", "All"), file: label("文件", "File"), directory: label("目录", "Directory"),
    url: label("网址", "URL"), path: label("待确认", "Unverified"),
  };
  const q = query.trim().toLowerCase();
  const hits = links.filter((item) => (item.text + "\n" + copyValue(item)).toLowerCase().includes(q));
  const filters: Filter[] = ["all", ...kinds.filter((kind) => kind !== "path" || filter === "path" || links.some((item) => item.kind === kind))];
  const rows = kinds.flatMap((kind) => hits.filter((row) => row.kind === kind && (filter === "all" || filter === kind)));
  const active = rows.find((row) => row.id === selection) ?? rows[0];
  const index = rows.indexOf(active);
  const rowAt = (i: number) => grid.current?.querySelector<HTMLElement>('[data-index="' + i + '"]');
  useEffect(() => { rowAt(index)?.scrollIntoView?.({ block: "nearest" }); }, [index, active?.id]);
  const more = (row: ViewportTarget, trigger: HTMLElement) => {
    if (busy) return;
    select(row.id);
    restore.current = trigger;
    const { left, bottom } = trigger.getBoundingClientRect();
    const items: MenuItem[] = [{
      label: expanded === row.id ? label("收起", "Collapse") : label("显示完整地址", "Show full address"),
      onClick: () => expand(expanded === row.id ? "" : row.id),
    }];
    if (row.kind === "url") {
      items.push(
        {
          label: t("webLinks.pluginMenu"),
          testId: WEB_LINK_MENU_TEST_IDS.openInternal,
          title: t("webLinks.unavailable"),
          onClick: () => void open(row, "internal"),
        },
        {
          label: t("webLinks.openSystem"),
          testId: WEB_LINK_MENU_TEST_IDS.openSystem,
          onClick: () => void open(row, "system"),
        },
      );
    } else if (!snapshot.reveal && !row.blocked) {
      if (row.kind !== "file") items.push({
        label: label("在新标签中打开", "Open in new tab"), onClick: () => void open(row, "new-tab"),
      });
      if (row.kind !== "directory") items.push({
        label: label("打开所在目录", "Show in Explorer"), onClick: () => void open(row, "reveal"),
      });
    }
    if (errors[row.id]) items.push({
      label: label("复制错误详情", "Copy error details"), onClick: () => void copy([row], errors[row.id]),
    });
    menu.showAt(left, bottom, items);
  };

  function keyboard(e: KeyboardEvent<HTMLElement>) {
    if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229 || menu.isOpen) return;
    const input = e.target === search.current;
    if (e.key === "Escape" && query) {
      e.preventDefault();
      setQuery("");
      search.current?.focus();
      return;
    }
    if (!active || !input && !grid.current?.contains(e.target as Node)) return;
    const row = rowAt(index);
    const step: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: 6, PageUp: -6, Home: -rows.length, End: rows.length };
    if (e.key in step && (!input || e.key.startsWith("Arrow"))) {
      const next = Math.max(0, Math.min(rows.length - 1, index + step[e.key]));
      select(rows[next].id);
      if (!input) rowAt(next)?.focus();
    } else if (e.key === "Enter" && (input || row === e.target)) {
      if (!e.repeat) void open(active);
    } else if (!input && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "c") {
      void copy([active]);
    } else if (!input && row && e.shiftKey && e.key === "F10") {
      more(active, row);
    } else if (!input && row && (e.key === "ArrowRight" || e.key === "ArrowLeft")) {
      const controls = [row, ...row.querySelectorAll<HTMLElement>("button:enabled")];
      const delta = e.key === "ArrowRight" ? 1 : -1;
      controls[(controls.indexOf(e.target as HTMLElement) + delta + controls.length) % controls.length].focus();
    } else return;
    e.preventDefault();
  }

  const closeLabel = label("关闭", "Close");
  const title = label("可视区中的路径和链接", "Paths and links in view");
  const searchLabel = label("搜索文件名、路径或网址", "Search file names, paths or URLs");
  return <Modal title={title} testId="terminal-links-dialog" initialFocus="[data-testid=terminal-links-search]"
    returnFocus={snapshot.terminal.textarea} size="wide" onCancel={cancel}
    footer={<>
      <span role="status" className="mr-auto text-ui-small text-[var(--taomni-text-muted)]">
        {status || label("↑↓ 选择 · Enter 打开 · Esc 关闭", "↑↓ Select · Enter Open · Esc Close")}
      </span>
      <Button data-testid="terminal-links-copy-all" disabled={!rows.length || !!busy} onClick={() => void copy(rows)}>
        {label("复制全部", "Copy all")}
      </Button>
      <Button data-testid="terminal-links-close" onClick={cancel}>{closeLabel}</Button>
    </>}>
    <div className="flex min-h-0 flex-col gap-2" style={{ height: "min(420px, 55vh)" }} onKeyDown={keyboard}>
      <input type="search" className="taomni-input w-full shrink-0" ref={search} data-testid="terminal-links-search"
        value={query} placeholder={searchLabel} aria-label={searchLabel} spellCheck={false}
        onChange={(event) => { setQuery(event.target.value); select(""); }} />
      <div className="flex flex-wrap items-center gap-1" role="radiogroup" aria-label={label("类型", "Type")}>
        {filters.map((kind, i) => <Button key={kind} role="radio" aria-checked={kind === filter}
          data-testid={"terminal-links-filter-" + kind} tabIndex={kind === filter ? 0 : -1}
          className={kind === filter ? "bg-[var(--taomni-selected)]" : ""} variant="ghost"
          onClick={() => { setFilter(kind); select(""); }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || !event.key.startsWith("Arrow")) return;
            event.preventDefault();
            const delta = ["ArrowDown", "ArrowRight"].includes(event.key) ? 1 : -1;
            const next = (i + delta + filters.length) % filters.length;
            setFilter(filters[next]);
            event.currentTarget.parentElement?.querySelectorAll("button")[next].focus();
          }}>
          {labels[kind]} {kind === "all" ? hits.length : hits.filter((row) => row.kind === kind).length}
        </Button>)}
        <span className="ml-auto text-ui-small text-[var(--taomni-text-muted)]">
          {label("按类型分组 · 已合并重复项", "Grouped by type · Duplicates merged")}
        </span>
      </div>
      {!links.length ? <p role="status">{label("当前可视区没有可识别的路径或链接。", "No paths or links found in view.")}</p>
        : !rows.length && <div data-testid="terminal-links-no-match" role="status">
          {label("没有匹配结果", "No matching results")} <Button onClick={() => {
            setQuery(""); setFilter("all"); search.current?.focus();
          }}>{label("清空筛选", "Clear filters")}</Button>
        </div>}
      <div ref={grid} role="grid" aria-label={title} className="min-h-0 flex-1 space-y-1 overflow-y-auto p-1">
        {rows.map((item, i) => {
          const Icon = icons[item.kind];
          const selected = active === item;
          const error = errors[item.id];
          const value = item.kind === "url" ? item.path : parentPath(item.path);
          const name = item.kind === "url" ? new URL(item.path).host : basename(item.path.replace(/[\\/]$/, "")) || item.path;
          const blocked = item.blocked === "ambiguous" ? label("路径边界不明确，仅可复制", "Ambiguous path. Copy only.")
            : item.blocked && label("无法映射到本机，仅可复制", "No local path mapping. Copy only.");
          return <div key={item.id} role="row" data-index={i} tabIndex={selected ? 0 : -1}
            data-testid="terminal-links-row" aria-selected={selected} data-kind={item.kind} title={item.path}
            className={"flex flex-wrap items-center gap-2 rounded border p-2 focus-visible:outline-2 focus-visible:outline-[var(--taomni-accent)] "
              + (selected ? "border-[var(--taomni-accent)] bg-[var(--taomni-selected)]" : "border-transparent hover:bg-[var(--taomni-hover)]")}
            onFocus={() => select(item.id)} onClick={() => select(item.id)}
            onContextMenu={(event) => { event.preventDefault(); more(item, event.currentTarget); }}
            onDoubleClick={(event) => { if (!(event.target as Element).closest("button")) void open(item); }}>
            <span role="gridcell" className="flex items-center gap-1 text-ui-small">
              <Icon aria-hidden="true" className="size-3.5" />{labels[item.kind]}
            </span>
            <div role="gridcell" className="min-w-0 flex-[1_1_10rem]">
              <div className="break-all font-semibold">{name}{item.line && " " + item.line + (item.column ? ":" + item.column : "")}
                {item.occurrences > 1 && " ×" + item.occurrences}</div>
              <div className="break-all text-ui-small text-[var(--taomni-text-muted)]">
                {expanded === item.id ? copyValue(item) : shorten(value)}
              </div>
              {blocked && <p className="text-ui-small">{blocked}</p>}
              {error && <p role="alert" className="text-ui-danger">{error}</p>}
            </div>
            <div role="gridcell" className="ml-auto flex items-center gap-1">
              <Button tabIndex={-1} variant={selected ? "primary" : "default"} busy={busy === item.id}
                disabled={!!busy || !!blocked} data-testid={error ? "terminal-links-retry" : "terminal-links-open"}
                onClick={() => void open(item)}>
                {error ? label("重试", "Retry") : label("打开", "Open")}
              </Button>
              <Button tabIndex={-1} disabled={!!busy} data-testid="terminal-links-copy" onClick={() => void copy([item])}>
                {label("复制", "Copy")}
              </Button>
              <IconButton tabIndex={-1} disabled={!!busy} label={label("更多操作", "More actions")}
                className="taomni-btn" data-testid="terminal-links-more" aria-haspopup="menu"
                onClick={(event) => more(item, event.currentTarget)}><Ellipsis className="size-3.5" /></IconButton>
            </div>
          </div>;
        })}
      </div>
      {menu.render}
    </div>
  </Modal>;
}
