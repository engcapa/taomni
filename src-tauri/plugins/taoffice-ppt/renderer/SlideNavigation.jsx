import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { SlideThumbnailMenu, thumbnailMenuAvailable } from "./SlideThumbnailMenu.jsx";
import { Check } from "lucide-react";

const { React } = globalThis.__taomniHost;
const { useEffect, useLayoutEffect, useRef, useState } = React;

function SlideThumbnail({ url, title }) {
  const [decoded, setDecoded] = useState(null);
  if (!url || decoded === false) return <span>{title}</span>;

  return <img src={url} alt="" draggable={false} data-image-ready={decoded === true}
    onLoad={() => setDecoded(true)} onError={() => setDecoded(false)} />;
}

export function SlideNavigation({ titles, slideIds, selected, thumbnails, width, height, active, select, reorder, observe, label,
  platform, changeStructure, thumbnailActions, hiddenSlides, sorter }) {
  const pane = useRef(null);
  const prefix = useRef({ text: "", time: 0 });
  const dragged = useRef(null);
  const [dropPosition, setDropPosition] = useState(null);
  useEffect(() => {
    const root = pane.current;
    if (!active || !root) { observe([]); return; }
    const visible = new Set();
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const index = Number(entry.target.dataset.slide) - 1;
        if (entry.isIntersecting) visible.add(index);
        else visible.delete(index);
      }
      observe([...visible].sort((a, b) => a - b));
    }, { root, rootMargin: "64px 0px" });
    for (const button of root.children) observer.observe(button);
    return () => observer.disconnect();
  }, [titles.length, slideIds, active, observe, Boolean(sorter)]);

  useLayoutEffect(() => {
    if (active) pane.current?.children[selected]?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected, active, Boolean(sorter)]);

  useEffect(() => {
    if (dragged.current && (!active || !reorder || dragged.current.slideIds !== slideIds)) finishDrag();
  }, [active, Boolean(reorder), slideIds]);

  const [menu, setMenu] = useState(null);
  const contextAvailable = active && thumbnailMenuAvailable && !!slideIds && !!thumbnailActions;
  const menuOpen = contextAvailable && menu && slideIds[selected] === menu.path;
  useLayoutEffect(() => {
    if (menu && !menuOpen) setMenu(null);
  }, [menu, menuOpen]);

  function openMenu(event, pointer) {
    const trigger = event.target.closest("[data-slide]");
    if (!contextAvailable || !trigger) return;
    event.preventDefault();
    event.stopPropagation();
    const index = Number(trigger.dataset.slide) - 1;
    trigger.focus({ preventScroll: true });
    select(index);
    setMenu({ path: slideIds[index], trigger,
      point: pointer && (event.clientX || event.clientY) ? { x: event.clientX, y: event.clientY } : null });
  }

  function keyDown(event) {
    if (!active || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey) return;
    if ((event.key === "ContextMenu" || event.shiftKey && event.key === "F10") && !event.ctrlKey && !event.metaKey) {
      openMenu(event, false);
      return;
    }
    if (event.shiftKey) return;
    const current = Number(event.target.closest("[data-slide]")?.dataset.slide) - 1;
    if (!Number.isInteger(current)) return;
    const mac = platform === "macos";
    const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    const plain = !event.metaKey && !event.ctrlKey;
    const duplicate = mod && event.key.toLowerCase() === "d";
    const remove = (plain && event.key === "Delete") || (mac && mod && event.key === "Backspace");
    if (changeStructure && current === selected && (duplicate || remove)) {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) changeStructure(duplicate ? "duplicate" : "delete");
      return;
    }
    if (!plain) return;
    const list = pane.current;
    if (sorter && event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      sorter.open(current);
      return;
    }
    const firstRow = list.firstElementChild.offsetTop;
    const nextRow = sorter ? Array.from(list.children).findIndex((button) => button.offsetTop !== firstRow) : 1;
    const columns = nextRow === -1 ? titles.length : nextRow;
    const step = Math.max(1, Math.floor(list.clientHeight / Math.max(1, list.children[current].offsetHeight))) * columns;
    const byKey = { ArrowUp: current - columns, ArrowDown: current + columns, Home: 0, End: titles.length - 1,
      PageUp: current - step, PageDown: current + step };
    if (sorter) Object.assign(byKey, { ArrowLeft: current - 1, ArrowRight: current + 1 });
    let next = byKey[event.key];
    if (next === undefined) {
      if (event.key.length !== 1 || !event.key.trim()) return;
      const now = Date.now();
      const text = (now - prefix.current.time < 700 ? prefix.current.text : "") + event.key.toLocaleLowerCase();
      prefix.current = { time: now, text };
      const match = titles.findIndex((_, offset) => titles[(current + 1 + offset) % titles.length].toLocaleLowerCase().startsWith(text));
      if (match < 0) return;
      next = (current + 1 + match) % titles.length;
    }
    event.preventDefault();
    event.stopPropagation();
    if (sorter && event.key.startsWith("Arrow") && (next < 0 || next >= titles.length)) return;
    next = Math.max(0, Math.min(titles.length - 1, next));
    list.children[next].focus({ preventScroll: true });
    select(next);
  }

  function finishDrag() {
    dragged.current = null;
    setDropPosition(null);
  }

  function dropTarget(event, target) {
    const drag = dragged.current;
    if (!drag || drag.slideIds !== slideIds || !active || !reorder || !event.dataTransfer) return null;
    const { from } = drag;
    const { left, top, width, height } = event.currentTarget.getBoundingClientRect();
    const before = sorter ? event.clientX < left + width / 2 : event.clientY < top + height / 2;
    const position = before ? "before" : "after";
    const insertion = target + (position === "after" ? 1 : 0);
    const to = insertion - (from < insertion ? 1 : 0);
    return { from, target, to, position };
  }

  return <><div ref={pane} className={sorter ? "taoffice-ppt-sorter-grid" : "taoffice-ppt-thumbnails"} role="listbox"
    aria-orientation={sorter ? undefined : "vertical"}
    aria-label={sorter ? label("幻灯片浏览", "Slide Sorter") : label("幻灯片缩略图", "Slide thumbnails")}
    data-testid={sorter ? "taoffice-ppt-slide-sorter" : "taoffice-ppt-thumbnails"}
    data-reordering={dragged.current != null} onKeyDown={keyDown} onContextMenu={(event) => openMenu(event, true)}>
    {titles.map((title, index) => {
      const number = index + 1;
      const hidden = hiddenSlides?.[index];
      const hiddenLabel = label("已隐藏", "Hidden");
      const name = label("第 " + number + " 张", "Slide " + number) + (title ? " · " + title : "")
        + (hidden ? " · " + hiddenLabel : "");
      const url = thumbnails.get(index);
      return <Button key={slideIds?.[index] ?? index} role="option" tabIndex={index === selected ? 0 : -1}
        aria-selected={index === selected} data-hidden={hidden || undefined} aria-haspopup={contextAvailable ? "menu" : undefined}
        aria-expanded={contextAvailable ? Boolean(menuOpen && menu.path === slideIds[index]) : undefined}
        aria-label={name} data-taomni-tooltip={dragged.current == null ? name : undefined}
        draggable={active && !!reorder && titles.length > 1}
        data-drop-position={dropPosition?.target === index ? dropPosition.position : undefined}
        onDragStart={(event) => {
          if (!active || !reorder || titles.length < 2) return;
          if (sorter) select(index);
          dragged.current = { from: index, slideIds };
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", name);
          setDropPosition({ target: -1 });
        }}
        onDragLeave={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) setDropPosition((previous) => previous?.target === index
            ? { target: -1 } : previous);
        }}
        onDragOver={(event) => {
          const drop = dropTarget(event, index);
          if (!drop) return;
          event.preventDefault();
          event.dataTransfer.dropEffect = drop.to === drop.from ? "none" : "move";
          const bounds = pane.current.getBoundingClientRect();
          if (event.clientY < bounds.top + 24) pane.current.scrollTop -= 12;
          else if (event.clientY > bounds.bottom - 24) pane.current.scrollTop += 12;
          setDropPosition((previous) => previous?.target === drop.target && previous?.position === drop.position
            ? previous : drop.to === drop.from ? null : drop);
        }}
        onDrop={(event) => {
          const drop = dropTarget(event, index);
          if (!drop) return;
          event.preventDefault();
          finishDrag();
          reorder(drop.from, drop.to);
        }}
        onDragEnd={finishDrag}
        data-testid="taoffice-ppt-thumbnail" data-slide={number} onDoubleClick={sorter ? () => sorter.open(index) : undefined}
        onClick={event => {
          event.currentTarget.focus({ preventScroll: true });
          select(index);
        }}>
        {!sorter && <span className="taoffice-ppt-thumb-number" aria-hidden="true">{number}</span>}
        <span className="taoffice-ppt-thumb-page" style={{ aspectRatio: width + " / " + height }}>
          <SlideThumbnail key={url} url={url} title={title || name} />
        </span>
        {sorter && <span className="taoffice-ppt-sorter-meta" aria-hidden="true">
          <span className="taoffice-ppt-thumb-number">{number}</span>
          <span className="taoffice-ppt-sorter-title">{title || label("（无标题）", "Untitled")}</span>
          {hidden && <span className="taoffice-ppt-sorter-hidden">{hiddenLabel}</span>}
          <Check size={14} className="taoffice-ppt-sorter-check" />
        </span>}
      </Button>;
    })}
  </div>
    {menuOpen && <SlideThumbnailMenu request={menu} close={() => setMenu(null)}
      commands={{ ...thumbnailActions, change: changeStructure }} count={titles.length}
      limit={thumbnailActions.limit} platform={platform} label={label} />}
  </>;
}
