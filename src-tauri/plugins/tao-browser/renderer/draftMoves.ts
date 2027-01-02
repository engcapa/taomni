import { useEffect, useRef, useState, type RefObject } from "react";
import type { DraftBatch, DraftChild, OpenDrafts } from "../../../crates/taomni-plugin-api/frontend/browserDrafts";
import type { Tab } from "./TabStrip";

export function blankTab(id: number, draft = ""): Tab {
  return { id, draft, draftId: crypto.randomUUID() };
}

export function received(batch: DraftBatch, next: () => number) {
  return batch.tabs.map((tab): Tab => ({
    id: next(), draftId: tab.id, draft: tab.draft, pinned: tab.pinned, editing: !!tab.draft,
  }));
}

type Snapshot = { active: boolean; tabs: Tab[]; selected: number };

interface Owner {
  host: string;
  identity: string;
  enabled: boolean;
  busy: boolean;
  open?: OpenDrafts;
  child?: DraftChild;
  input: RefObject<HTMLInputElement | null>;
  current: RefObject<Snapshot>;
  sequence: RefObject<number>;
  apply: (tabs: Tab[], selected: number) => void;
  activate: () => void;
}

function drafts(owner: Owner, group: boolean): DraftBatch | undefined {
  if (!owner.enabled || owner.busy) return;
  const { tabs, selected } = owner.current.current;
  const current = tabs.find((x) => x.id === selected);
  if (!current?.draftId) return;
  const moving = group ? tabs : [current];
  if (moving.some((x) => !x.draftId || x.ephemeral || x.port || x.source || x.preview ||
    x.status || x.submitted || x.error || x.media || x.tools)) return;
  return {
    host: owner.host, identity: owner.identity, selected: current.draftId,
    tabs: moving.map((tab) => ({ id: tab.draftId!, draft: tab.draft, pinned: !!tab.pinned })),
  };
}

export function useDraftMoves(owner: Owner) {
  const latest = useRef(owner);
  latest.current = owner;
  const [stage, setStage] = useState<"opening" | "away" | "failed">();
  const flight = useRef<AbortController | null>(null);
  const focus = useRef(false);
  useEffect(() => {
    if (!owner.child || !owner.enabled) return;
    focus.current = true;
    return owner.child.subscribe(() => drafts(latest.current, true));
  }, [owner.child, owner.enabled]);
  useEffect(() => {
    if (focus.current && owner.current.current.active && !owner.busy && owner.input.current) {
      focus.current = false;
      owner.input.current.focus();
    }
  });
  useEffect(() => {
    setStage(undefined);
    return () => {
      flight.current?.abort();
      flight.current = null;
    };
  }, [owner.open, owner.enabled, owner.host, owner.identity]);

  async function move(group: boolean) {
    const batch = drafts(owner, group);
    if (flight.current || !batch || !owner.open || owner.child || !owner.current.current.active) return;
    const controller = new AbortController();
    flight.current = controller;
    setStage("opening");
    const entries = new Set(batch.tabs.map((d) => d.id));
    let placeholder: number | undefined;
    let position = 0;
    let committed = false;
    const matches = () => !controller.signal.aborted && latest.current.host === batch.host &&
      latest.current.identity === batch.identity && latest.current.enabled;
    const adopt = () => {
      const view = latest.current;
      const { active, tabs } = view.current.current;
      if (committed || !matches() || !active ||
        JSON.stringify(drafts(view, group)) !== JSON.stringify(batch)) return false;
      const remaining = tabs.filter((tab) => !tab.draftId || !entries.has(tab.draftId));
      position = tabs.findIndex((tab) => tab.draftId === batch.selected);
      if (!remaining.length) {
        placeholder = ++view.sequence.current;
        remaining.push(blankTab(placeholder));
      }
      committed = true;
      view.apply(remaining, remaining[Math.min(position, remaining.length - 1)].id);
      setStage("away");
      return true;
    };
    const restore = (back: DraftBatch) => {
      const view = latest.current;
      if (!committed || !matches() || back.host !== view.host || back.identity !== view.identity) return false;
      const existing = view.current.current.tabs.filter((tab) =>
        tab.id !== placeholder || tab.draft || tab.editing || tab.pinned || tab.port || tab.submitted);
      if (existing.length + back.tabs.length > 32 ||
        existing.some((tab) => back.tabs.some((entry) => entry.id === tab.draftId))) return false;
      const returned = received(back, () => ++view.sequence.current);
      const selected = returned.find((tab) => tab.draftId === back.selected);
      if (!selected) return false;
      existing.splice(group ? 0 : position, 0, ...returned);
      const ordered = [...existing.filter((x) => x.pinned), ...existing.filter((x) => !x.pinned)];
      committed = false;
      focus.current = true;
      view.apply(ordered, selected.id);
      view.activate();
      return true;
    };
    try {
      await owner.open(batch, adopt, restore, controller.signal);
      if (matches()) setStage(undefined);
    } catch {
      if (matches()) {
        focus.current = true;
        setStage("failed");
      }
    } finally {
      if (flight.current === controller) flight.current = null;
    }
  }
  const available = !!owner.open && !owner.child;
  return {
    stage,
    cancel: () => {
      if (stage !== "opening") return;
      flight.current?.abort();
      flight.current = null;
      focus.current = true;
      setStage(undefined);
    },
    actions: available ? {
      single: !flight.current && !!drafts(owner, false),
      group: !flight.current && owner.current.current.tabs.length > 1 && !!drafts(owner, true),
      move,
    } : undefined,
  };
}
