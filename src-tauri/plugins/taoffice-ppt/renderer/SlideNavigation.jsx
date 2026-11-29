import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";

const { React } = globalThis.__taomniHost;
const { useEffect, useLayoutEffect, useRef, useState } = React;

function SlideThumbnail({ url, title }) {
  const [decoded, setDecoded] = useState(null);
  if (!url || decoded === false) return <span>{title}</span>;

  return <img src={url} alt="" draggable={false} data-image-ready={decoded === true}
    onLoad={() => setDecoded(true)} onError={() => setDecoded(false)} />;
}

export function SlideNavigation({ titles, slideIds, selected, thumbnails, width, height, active, select, reorder, observe, label,
  platform, changeStructure }) {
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
  }, [titles.length, slideIds, active, observe]);

  useLayoutEffect(() => {
    if (active) pane.current?.children[selected]?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected, active]);

  function keyDown(event) {
    if (!active || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.shiftKey) return;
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
    const step = Math.max(1, Math.floor(list.clientHeight / Math.max(1, list.children[current].offsetHeight)));
    const byKey = { ArrowUp: current - 1, ArrowDown: current + 1, Home: 0, End: titles.length - 1,
      PageUp: current - step, PageDown: current + step };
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
    next = Math.max(0, Math.min(titles.length - 1, next));
    list.children[next].focus({ preventScroll: true });
    select(next);
  }

  function finishDrag() {
    dragged.current = null;
    setDropPosition(null);
  }

  function dropTarget(event, target) {
    const from = dragged.current;
    if (from == null || !active || !reorder || !event.dataTransfer) return null;
    const { top, height } = event.currentTarget.getBoundingClientRect();
    const position = event.clientY < top + height / 2 ? "before" : "after";
    const insertion = target + (position === "after" ? 1 : 0);
    const to = insertion - (from < insertion ? 1 : 0);
    return { from, target, to, position };
  }

  return <div ref={pane} className="taoffice-ppt-thumbnails" role="listbox" aria-orientation="vertical"
    aria-label={label("幻灯片缩略图", "Slide thumbnails")} data-testid="taoffice-ppt-thumbnails"
    data-reordering={dragged.current != null} onKeyDown={keyDown}>
    {titles.map((title, index) => {
      const number = index + 1;
      const name = label("第 " + number + " 张", "Slide " + number) + (title ? " · " + title : "");
      const url = thumbnails.get(index);
      return <Button key={slideIds?.[index] ?? index} role="option" tabIndex={index === selected ? 0 : -1}
        aria-selected={index === selected} aria-label={name} data-taomni-tooltip={dragged.current == null ? name : undefined}
        draggable={active && !!reorder && titles.length > 1}
        data-drop-position={dropPosition?.target === index ? dropPosition.position : undefined}
        onDragStart={(event) => {
          if (!active || !reorder || titles.length < 2) return;
          dragged.current = index;
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", name);
          setDropPosition({ target: -1 });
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
        data-testid="taoffice-ppt-thumbnail" data-slide={number} onClick={event => {
          event.currentTarget.focus({ preventScroll: true });
          select(index);
        }}>
        <span className="taoffice-ppt-thumb-number" aria-hidden="true">{number}</span>
        <span className="taoffice-ppt-thumb-page" style={{ aspectRatio: width + " / " + height }}>
          <SlideThumbnail key={url} url={url} title={title || name} />
        </span>
      </Button>;
    })}
  </div>;
}
