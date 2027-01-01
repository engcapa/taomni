import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { observeElementOffsetClean } from "../../lib/virtualOffsetObserver";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useAppStore } from "../../stores/appStore";
import { toggleRun, useFeedView } from "./feedView";

export type FeedRow = { key: string; position: number; size: number; current: boolean } & (
  | { kind: "run"; name: string; id: string; expanded: boolean; count: number }
  | { kind: "task"; task: OrchestrationTask; parent: number }
);

interface Props {
  rows: FeedRow[];
  onSelect: (id: string) => void;
  renderTask: (task: OrchestrationTask) => ReactNode;
}

export function FleetRunTree({ rows, onSelect, renderTask }: Props) {
  const t = useT();
  const host = useRef<HTMLDivElement>(null);
  const font = useAppStore((state) => state.uiFontSize);
  const typed = useRef({ prefix: "", time: 0 });
  const [cursor, setCursor] = useState<string | null>(null);
  const pending = useRef<string | null>(null);
  const reveal = useFeedView((s) => s.reveal);
  const seen = useRef(reveal);
  const match = rows.findIndex((row) => row.key === cursor);
  const selected = rows.findIndex((row) => row.current && row.kind === "task");
  const active = match >= 0 ? match : selected >= 0 ? selected : Math.max(0, rows.findIndex((row) => row.current));
  const virtual = rows.length > 1000;
  const [initial] = useState(() => useFeedView.getState().scrollTop);
  const list = useVirtualizer({
    count: rows.length,
    getScrollElement: () => host.current,
    getItemKey: (index) => rows[index].key,
    estimateSize: (i) => rows[i].kind === "run" ? 20 + font * 2.5 : 40 + font * 4,
    enabled: virtual,
    initialOffset: initial,
    initialRect: { width: 320, height: 600 },
    useAnimationFrameWithResizeObserver: true,
    observeElementOffset: observeElementOffsetClean,
    overscan: 6,
    // Keep the sole keyboard tab stop mounted even when scrolled out of view.
    rangeExtractor: (range) => {
      const items = defaultRangeExtractor(range);
      return items.includes(active) ? items : [...items, active].sort((a, b) => a - b);
    },
  });
  const items = list.getVirtualItems();
  useLayoutEffect(() => {
    if (virtual) list.measure();
  }, [font, list, virtual]);
  useLayoutEffect(() => {
    const node = host.current;
    if (node && initial) node.scrollTop = initial;
  }, [initial]);
  useLayoutEffect(() => {
    if (seen.current === reveal || selected < 0 || !host.current) return;
    seen.current = reveal;
    pending.current = null;
    setCursor(rows[selected].key);
    if (virtual) list.scrollToIndex(selected, { align: "auto" });
    else host.current.querySelector(`[data-feed-index="${selected}"]`)?.scrollIntoView?.({ block: "nearest" });
  }, [reveal, selected, list, virtual, rows]);
  useLayoutEffect(() => {
    if (!pending.current || !host.current) return;
    if (rows[active]?.key !== pending.current) {
      pending.current = null;
      return;
    }
    const element = host.current.querySelector<HTMLButtonElement>(`[data-feed-index="${active}"]`);
    if (!element) return;
    pending.current = null;
    if (document.activeElement !== document.body && !host.current.contains(document.activeElement)) return;
    element.focus({ preventScroll: true });
    if (!virtual) element.scrollIntoView?.({ block: "nearest" });
  }, [active, items, rows, virtual]);

  function navigate(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 ||
      event.altKey || event.ctrlKey || event.metaKey) return;
    const printable = event.key !== " " && [...event.key].length === 1;
    if (event.shiftKey && !printable) return;
    if (!printable) typed.current.prefix = "";
    const row = rows[index];
    const page = Math.max(1, Math.floor((host.current?.clientHeight || 600) / (event.currentTarget.offsetHeight || 88)));
    let target = index;
    switch (event.key) {
      case "ArrowUp": target--; break;
      case "ArrowDown": target++; break;
      case "Home": target = 0; break;
      case "End": target = rows.length - 1; break;
      case "PageUp": target -= page; break;
      case "PageDown": target += page; break;
      case "ArrowLeft":
        if (row.kind === "task") target = row.parent;
        else if (row.expanded) toggleRun(row.key);
        break;
      case "ArrowRight":
        if (row.kind === "run") {
          if (!row.expanded) toggleRun(row.key);
          else target++;
        }
        break;
      default: {
        if (!printable) return; // Native buttons handle Enter and Space.
        const now = Date.now();
        const letter = event.key.toLowerCase();
        const prior = now - typed.current.time < 700 ? typed.current.prefix : "";
        const prefix = prior === letter ? letter : prior + letter;
        typed.current = { prefix, time: now };
        const start = prior && prior !== letter ? 0 : 1;
        for (let offset = start; offset < rows.length + start; offset++) {
          const i = (index + offset) % rows.length;
          const candidate = rows[i];
          const fields = candidate.kind === "run" ? [candidate.name, candidate.id] :
            [candidate.task.title, candidate.task.id, candidate.task.agentId];
          if (fields.some((field) => field.toLowerCase().startsWith(prefix))) {
            target = i;
            break;
          }
        }
      }
    }
    event.preventDefault();
    event.stopPropagation();
    target = Math.max(0, Math.min(target, rows.length - 1));
    if (target === index) return;
    pending.current = rows[target].key;
    setCursor(rows[target].key);
    if (virtual) list.scrollToIndex(target, { align: "auto" });
  }

  function render(row: FeedRow, index: number) {
    const attributes = {
      role: "treeitem",
      "data-feed-index": index,
      "aria-posinset": row.position,
      "aria-setsize": row.size,
      tabIndex: index === active ? 0 : -1,
      onFocus: () => setCursor(row.key),
      onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => navigate(event, index),
    };
    if (row.kind === "task") return (
      <button type="button" {...attributes} aria-level={2} aria-selected={row.current}
        data-testid={`fleet-task-item-${row.task.id}`} data-selected={row.current || undefined}
        onClick={() => { setCursor(row.key); onSelect(row.task.id); }}
        className={`w-full rounded border p-2.5 text-left transition-colors focus-visible:ring-2 focus-visible:ring-[var(--taomni-accent)] ${
          row.current
            ? "border-l-[3px] border-[var(--taomni-accent)] bg-[var(--taomni-selected)]"
            : "border-[var(--taomni-card-border)] bg-[var(--taomni-card-bg)] hover:bg-[var(--taomni-hover)]"
        }`}>
        {renderTask(row.task)}
      </button>
    );
    const Icon = row.expanded ? ChevronDown : ChevronRight;
    return (
      <button type="button" {...attributes} data-testid="fleet-group" aria-level={1} aria-expanded={row.expanded}
        aria-label={t(row.expanded ? "orchestration.feedCollapse" : "orchestration.feedExpand",
          { title: row.name, id: row.id, count: row.count }) +
          (row.current && !row.expanded ? " · " + t("orchestration.feedCurrentGroup") : "")}
        onClick={(event) => { event.currentTarget.focus(); toggleRun(row.key); }}
        className="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-xs font-semibold text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)] focus-visible:ring-2 focus-visible:ring-[var(--taomni-accent)]">
        <Icon className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="min-w-0 flex-1">
          <span className="block truncate" title={row.name}>{row.name}</span>
          {row.id && <bdi className="block truncate font-mono text-ui-small font-normal" title={row.id}>{row.id}</bdi>}
          {row.current && !row.expanded && <span className="block text-ui-small text-[var(--taomni-info-text)]">
            {t("orchestration.feedCurrentGroup")}
          </span>}
        </span>
        <span className="tabular-nums">{row.count}</span>
      </button>
    );
  }

  return (
    <div ref={host} data-testid="fleet-run-tree" role="tree" aria-label={t("orchestration.feedTree")}
      className="min-h-0 flex-1 overflow-y-auto px-2"
      onScroll={(event) => useFeedView.setState({ scrollTop: event.currentTarget.scrollTop })}>
      {/* Stable keyed parents retain focus when folding crosses the virtualization threshold. */}
      <div role="none" className="relative" style={virtual ? { height: list.getTotalSize() } : undefined}>
        {virtual ? items.map((item) => (
          <div role="none" key={item.key} data-index={item.index} ref={list.measureElement}
            className="absolute left-0 top-0 w-full py-1" style={{ transform: `translateY(${item.start}px)` }}>
            {render(rows[item.index], item.index)}
          </div>
        )) : rows.map((row, i) => <div role="none" key={row.key} className="py-1">{render(row, i)}</div>)}
      </div>
    </div>
  );
}
