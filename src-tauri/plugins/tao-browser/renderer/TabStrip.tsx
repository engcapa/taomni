import { CodeXml, ChevronDown, ChevronLeft, ChevronRight, Globe, Loader2, Pin, Plus, VenetianMask, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { ModuleActionMenu } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs";
import type { Preview, Translate } from "./control";
import type { MediaState } from "./media";
import type { ToolStatus } from "./pageTools";
import type { Binding, PagePort, Status } from "./PageSurface";

export type Tab = {
  port?: PagePort;
  tools?: ToolStatus;
  media?: MediaState;
  source?: { owner: Binding; parent: number; document: number; origin: string; snapshot: boolean; wrap: boolean };
  id: number;
  draft: string;
  draftId?: string;
  submitted?: boolean;
  preview?: Preview;
  error?: boolean | "admission" | "pairing" | "startup";
  ephemeral?: boolean;
  pinned?: boolean;
  status?: Status;
  editing?: boolean;
};

export function tabName(tab: Tab, t: Translate) {
  const origin = tab.source?.origin || tab.status?.origin || tab.preview?.origin;
  const title = origin ? origin.replace(/^https?:\/\//, "").replace(/\/$/, "") : t("New tab", "新标签页");
  return (tab.media?.tracks.some((track) => track.phase === "active") ? t("Capturing · ", "采集中 · ") : "") +
    (tab.ephemeral ? t("Private · ", "无痕 · ") : "") +
    (tab.source ? t("Source · ", "源码 · ") : "") + title;
}

export function reorder(tabs: Tab[], id: number, target: number, after: boolean) {
  const moved = tabs.find((tab) => tab.id === id);
  const rest = tabs.filter((tab) => tab.id !== id);
  const index = rest.findIndex((tab) => tab.id === target);
  if (!moved || index === -1 || !!moved.pinned !== !!rest[index].pinned) return tabs;
  rest.splice(index + Number(after), 0, moved);
  return rest;
}

export function togglePin(tabs: Tab[], id: number) {
  const current = tabs.find((tab) => tab.id === id);
  if (!current) return tabs;
  const rest = tabs.filter((tab) => tab.id !== id);
  const boundary = rest.filter((tab) => tab.pinned).length;
  rest.splice(boundary, 0, { ...current, pinned: !current.pinned });
  return rest;
}

type Props = {
  t: Translate;
  tabs: Tab[];
  selected: number;
  select: (id: number) => void;
  close: (id: number) => void;
  add: () => void;
  addPrivate: () => void;
  move: (id: number, target: number, after: boolean) => void;
};

export function TabStrip({ t, tabs, selected, select, close, add, addPrivate, move }: Props) {
  const rail = useRef<HTMLDivElement>(null);
  const drag = useRef<number | null>(null);
  const [drop, setDrop] = useState<{ id: number; after: boolean }>();
  const [overflow, setOverflow] = useState(false);
  const full = tabs.length >= 32;
  useEffect(() => {
    const node = rail.current;
    if (!node) return;
    const measure = () => setOverflow(node.scrollWidth > node.clientWidth + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [tabs.length]);
  useEffect(() => {
    const node = rail.current;
    const item = node?.querySelector<HTMLElement>('[aria-selected="true"]')?.parentElement;
    if (!item || !node) return;
    const rect = item.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    if (rect.left < box.left) node.scrollLeft += rect.left - box.left;
    else if (rect.right > box.right) node.scrollLeft += rect.right - box.right;
  }, [selected, tabs.length, overflow, tabs.findIndex((tab) => tab.id === selected)]);
  const reset = () => { drag.current = null; setDrop(undefined); };
  return <div className="tb-strip taomni-inline-window-actions" data-testid="bv2-tab-strip">
    {overflow && <IconButton label={t("Scroll tabs left", "向左滚动标签")} onClick={() => rail.current?.scrollBy(-160, 0)}>
      <ChevronLeft size={14} />
    </IconButton>}
    <div className="tb-rail" ref={rail}>
      <SectionTabs className="tb-document-tabs" aria-label={t("Web pages", "网页标签")}>
        {tabs.map((tab) => {
          const title = tabName(tab, t);
          const active = tab.id === selected;
          const Glyph = tab.source ? CodeXml : tab.status?.loading ? Loader2 : tab.pinned ? Pin : tab.ephemeral ? VenetianMask : Globe;
          return <div key={tab.id} className="tb-tab" data-current={active} data-pinned={!!tab.pinned}
            data-testid="bv2-document-tab" data-tab-id={tab.draftId ?? "reader-" + tab.id} data-active={active}
            data-phase={tab.source ? "source" : tab.port ? "live" : tab.preview ? "preview" : tab.submitted ? "submitted" : "blank"}
            data-kind={tab.source ? "source" : tab.ephemeral ? "private" : "web"}
            data-drop-side={drop?.id === tab.id ? drop.after ? "after" : "before" : undefined}
            onDragOver={(event) => {
              const source = tabs.find((x) => x.id === drag.current);
              if (!source || source === tab || !!source.pinned !== !!tab.pinned) return;
              event.preventDefault();
              const box = event.currentTarget.getBoundingClientRect();
              setDrop({ id: tab.id, after: event.clientX > box.left + box.width / 2 });
            }}
            onDrop={(event) => {
              if (drag.current === null || drop?.id !== tab.id) return;
              event.preventDefault();
              move(drag.current, tab.id, drop.after);
              reset();
            }}>
            <Button {...sectionTab(active)} variant="ghost" data-taomni-tooltip={title}
              className="tb-tab-label" onClick={() => select(tab.id)} draggable
              onDragStart={(e) => {
                drag.current = tab.id;
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("application/x-taomni-browser-tab", "move");
              }} onDragEnd={reset}
              onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }}
              onAuxClick={(e) => { if (e.button === 1) close(tab.id); }}>
              <Glyph size={14} aria-hidden="true" className={tab.status?.loading ? "animate-spin" : undefined} />
              <span dir="auto">{title}</span>
            </Button>
            <IconButton className="tb-close" label={t("Close tab", "关闭标签")}
              data-testid={active ? "bv2-close-tab" : undefined} tabIndex={active ? 0 : -1}
              onClick={() => close(tab.id)}><X size={14} /></IconButton>
          </div>;
        })}
      </SectionTabs>
    </div>
    {overflow && <IconButton label={t("Scroll tabs right", "向右滚动标签")} onClick={() => rail.current?.scrollBy(160, 0)}>
      <ChevronRight size={14} />
    </IconButton>}
    <IconButton label={t("New tab", "新建标签")} data-testid="bv2-new-tab" disabled={full} onClick={add}>
      <Plus size={14} />
    </IconButton>
    <IconButton label={t("New private tab · Direct", "新建无痕标签 · 直连")} data-testid="bv2-private"
      disabled={full} onClick={addPrivate}><VenetianMask size={14} /></IconButton>
    <div className="tb-tab-menu" data-taomni-tooltip={t("All tabs", "全部标签页")}>
      <ModuleActionMenu label={t("All tabs", "全部标签页")} testId="bv2-all-tabs" closeLabel={t("Close", "关闭")}
        items={tabs.map((tab) => ({
          label: tabName(tab, t), role: "menuitemradio", checked: tab.id === selected,
          testId: "bv2-select-tab-" + tab.id, onClick: () => select(tab.id),
        }))}><ChevronDown size={14} aria-hidden="true" /></ModuleActionMenu>
    </div>
  </div>;
}
