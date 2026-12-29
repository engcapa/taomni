import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { AppWindow, ChevronDown, ChevronLeft, ChevronRight, FileCode2, PanelTopOpen, X } from "lucide-react";
import { useT } from "../../../lib/i18n";
import { writeText } from "../../../lib/clipboard";
import type { LocalHtmlReference } from "../../../lib/ipc/localHtml";
import { orderedHtmlReferences, type LocalHtmlOwner, type ViewerSnapshot } from "../../../lib/openFile/localHtmlOwner";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { useDocumentStore } from "../../../stores/documentStore";
import { useContextMenu, type MenuItem } from "../../ContextMenu";
import { Button } from "../../ui/Button";

interface Props {
  owner: LocalHtmlOwner;
  state: ViewerSnapshot;
  busy: boolean;
  canDetach: boolean;
  detached: boolean;
  close(ids: string[]): void;
  move(ids: string[]): void;
  notify(text: string): void;
}

export function HtmlDocumentTabs({ owner, state, busy, canDetach, detached, close, move, notify }: Props) {
  const t = useT();
  const tabs = orderedHtmlReferences(state);
  const documents = useDocumentStore(s => s.documents);
  const strip = useRef<HTMLDivElement>(null);
  const items = useRef(new Map<string, HTMLButtonElement>());
  const trigger = useRef<HTMLButtonElement | null>(null);
  const [edges, setEdges] = useState({ left: false, right: false });
  const [drop, setDrop] = useState<{ id: string; after: boolean }>();
  const drag = useRef<string | null>(null);
  const menu = useContextMenu({ onClose(reason) {
    if (reason === "escape" && trigger.current?.isConnected) trigger.current.focus();
  } });

  useLayoutEffect(() => {
    const row = strip.current;
    if (!row) return;
    const measure = () => {
      const left = row.scrollLeft > 1;
      const right = row.scrollWidth - row.clientWidth - row.scrollLeft > 1;
      setEdges(prev => prev.left === left && prev.right === right ? prev : { left, right });
    };
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : undefined;
    observer?.observe(row);
    row.addEventListener("scroll", measure);
    window.addEventListener("resize", measure);
    if (state.activeId) items.current.get(state.activeId)?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
    measure();
    return () => {
      observer?.disconnect();
      row.removeEventListener("scroll", measure);
      window.removeEventListener("resize", measure);
    };
  }, [state]);

  const closeMenu = menu.close;
  useEffect(() => { closeMenu(); }, [state, busy, closeMenu]);
  const select = (doc: LocalHtmlReference) => {
    if (busy || !owner.activate(doc.id)) return;
    items.current.get(doc.id)?.focus();
  };
  const ids = (refs: readonly LocalHtmlReference[]) => refs.map(item => item.id);
  const actions = (doc: LocalHtmlReference): MenuItem[] => {
    const index = tabs.indexOf(doc);
    const entries: MenuItem[] = [
      { label: t("browser.closeTab"), testId: "html-tab-menu-close", onClick: () => close([doc.id]) },
    ];
    if (tabs.length > 1) entries.push({
      label: t("browser.closeOtherTabs"), testId: "html-tab-menu-close-others",
      onClick: () => close(ids(tabs.filter(item => item !== doc))),
    });
    if (index < tabs.length - 1) entries.push({
      label: t("browser.closeTabsRight"), testId: "html-tab-menu-close-right",
      onClick: () => close(ids(tabs.slice(index + 1))),
    });
    entries.push({ label: t("browser.closeAllTabs"), testId: "html-tab-menu-close-all", onClick: () => close(ids(tabs)) });
    if (canDetach) entries.push({
      label: t("browser.moveTabToDetached"), testId: "html-tab-menu-detach", onClick: () => move([doc.id]),
    });
    entries.push({
      label: t("html.copyPath"), testId: "html-tab-menu-copy-path",
      onClick: () => void writeText(doc.path).then(() => notify(t("html.pathCopied")), () => notify(t("html.copyFailed"))),
    });
    return entries;
  };
  const key = (event: KeyboardEvent<HTMLButtonElement>, doc: LocalHtmlReference, index: number) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229 || busy) return;
    if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
      event.preventDefault();
      trigger.current = event.currentTarget;
      const box = event.currentTarget.getBoundingClientRect();
      menu.showAt(box.left, box.bottom, actions(doc));
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    const next = event.key === "ArrowRight" ? (index + 1) % tabs.length
      : event.key === "ArrowLeft" ? (index + tabs.length - 1) % tabs.length
      : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : -1;
    if (next < 0) return;
    event.preventDefault();
    event.stopPropagation();
    select(tabs[next]);
  };
  const overflow = edges.left || edges.right;
  return (
    <div className="html-doc-tabs" data-testid="html-document-tabs" data-window-kind={detached ? "detached" : "main"}>
      {overflow && <Button variant="ghost" aria-label={t("html.scrollLeft")} title={t("html.scrollLeft")}
        disabled={!edges.left} onClick={() => strip.current?.scrollBy({ left: -180 })}><ChevronLeft className="size-3.5" /></Button>}
      <div className="html-doc-scroll" role="tablist" aria-label={t("html.workspaceTitle")} ref={strip}>
        {tabs.map((doc, index) => {
          const active = state.activeId === doc.id;
          const dirty = documents[documentPathKey(doc.path)]?.dirty;
          const pending = state.pending?.includes(doc);
          return (
            <div className="html-doc-tab" key={doc.id} data-testid="html-document-tab" data-tab-id={doc.id}
              data-kind="local" data-active={active} data-phase={pending ? "pending" : "ready"}
              data-generation={doc.generation}
              data-drop-side={drop?.id === doc.id ? (drop.after ? "after" : "before") : undefined}
              data-dirty={!!dirty} draggable={!busy}
              onDragStart={event => {
                drag.current = doc.id;
                event.dataTransfer.effectAllowed = "move";
                event.dataTransfer.setData("application/x-taomni-html-document", doc.id);
              }}
              onDragOver={event => {
                if (busy || !drag.current) return;
                event.preventDefault();
                const box = event.currentTarget.getBoundingClientRect();
                setDrop({ id: doc.id, after: event.clientX >= box.left + box.width / 2 });
              }}
              onDrop={event => {
                if (busy || !drag.current || drop?.id !== doc.id) return;
                event.preventDefault();
                owner.reorder(drag.current, doc.id, drop.after);
                drag.current = null;
                setDrop(undefined);
              }}
              onDragEnd={event => {
                if (!busy && canDetach && drag.current === doc.id && event.dataTransfer.dropEffect === "none"
                  && (event.clientX < 0 || event.clientY < 0 || event.clientX > innerWidth || event.clientY > innerHeight)) {
                  move([doc.id]);
                }
                drag.current = null;
                setDrop(undefined);
              }}
              onAuxClick={event => {
                if (event.button === 1 && !busy) { event.preventDefault(); close([doc.id]); }
              }}
              onContextMenu={event => {
                event.preventDefault();
                if (busy) return;
                trigger.current = items.current.get(doc.id) ?? null;
                menu.show(event, actions(doc));
              }}>
              <button type="button" role="tab" id={`html-tab-${doc.id}`} aria-selected={active} tabIndex={active ? 0 : -1}
                aria-controls="html-document-panel" title={doc.path} disabled={busy}
                ref={node => { if (node) items.current.set(doc.id, node); else items.current.delete(doc.id); }}
                onKeyDown={event => key(event, doc, index)} onClick={() => select(doc)}>
                <FileCode2 aria-hidden="true" className="size-3.5 shrink-0" />
                <span data-testid="html-document-title" className="min-w-0 truncate">{doc.name}</span>
              </button>
              <Button variant="ghost" className="html-doc-close" aria-label={t("html.closeDocument", { name: doc.name })}
                title={t("browser.closeTab")} data-testid="html-document-close" disabled={busy}
                tabIndex={active ? 0 : -1} onClick={() => close([doc.id])}>
                <X aria-hidden="true" className="size-3.5" />
              </Button>
            </div>
          );
        })}
      </div>
      {overflow && <>
        <Button variant="ghost" aria-label={t("html.scrollRight")} title={t("html.scrollRight")}
          disabled={!edges.right} onClick={() => strip.current?.scrollBy({ left: 180 })}><ChevronRight className="size-3.5" /></Button>
        <Button variant="ghost" aria-label={t("html.allPreviews")} title={t("html.allPreviews")} aria-haspopup="menu"
          disabled={busy} onClick={event => {
            trigger.current = event.currentTarget;
            const box = event.currentTarget.getBoundingClientRect();
            menu.showAt(box.left, box.bottom, tabs.map(doc => ({
              label: doc.name, title: doc.path, checked: doc.id === state.activeId, onClick: () => select(doc),
            })));
          }}><ChevronDown className="size-3.5" /></Button>
      </>}
      {detached && tabs.length > 0 && <Button variant="ghost" data-testid="html-return-to-main" disabled={busy}
        title={t("html.returnToMain")} aria-label={t("html.returnToMain")} onClick={() => move(ids(tabs))}>
        <PanelTopOpen aria-hidden="true" className="size-3.5" />
      </Button>}
      {canDetach && tabs.length > 0 && <Button variant="ghost" data-testid="html-detach-group" disabled={busy}
        title={t("browser.moveGroupHint")} aria-label={t("browser.moveGroup")} onClick={() => move(ids(tabs))}>
        <AppWindow className="size-3.5" aria-hidden="true" />
      </Button>}
      {menu.render}
    </div>
  );
}
