import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { MAX_SLIDE_TEXT } from "./slideText.js";
import { shapeFrameKey, shapeFrameStyle } from "./presentationTransforms.js";
import { useCanvasTransform } from "./useCanvasTransform.js";

const { React } = globalThis.__taomniHost;

export function SlideCanvas({ width, height, active, boxes, draft, requested, label, dimensions, path, busy, platform,
  connector, connections = [], onSelect, children }) {
  const root = React.useRef(null);
  const input = React.useRef(null);
  const buttons = React.useRef(new Map());
  const consumed = React.useRef(null);
  const returnTo = React.useRef(null);
  const composing = React.useRef(false);
  const imeEscape = React.useRef(false);
  const focusedConnector = React.useRef(false);
  const [extent, setExtent] = React.useState(null);
  const [selected, setSelected] = React.useState(null);
  const [editing, setEditing] = React.useState(null);
  const objects = connector ? boxes.filter(({ connectable }) => connectable)
    : boxes.filter(({ paragraphs, move, resize }) => paragraphs.length || move || resize);
  const available = objects.some(({ id }) => id === selected) ? selected : objects[0]?.id;
  const editingBox = active && !connector && objects.some(({ id }) => id === editing) ? editing : null;
  const transform = useCanvasTransform({ dimensions, extent, revision: draft.revision, active, busy: busy || Boolean(connector),
    commit: dimensions && ((box, frame) => {
      const key = shapeFrameKey(path, box.id);
      const edits = new Map(draft.edits);
      const original = box.frame;
      const current = edits.get(key) ?? original;
      if (Object.keys(current).every((name) => frame[name] === current[name])) return;
      if (Object.keys(original).every((name) => frame[name] === original[name])) edits.delete(key);
      else edits.set(key, frame);
      draft.replaceEdits(edits);
    }),
  });

  React.useLayoutEffect(() => {
    const node = root.current;
    if (!node) return;
    const observer = new ResizeObserver(([entry]) => {
      const { width: availableWidth, height: availableHeight } = entry.contentRect;
      const scale = Math.min(availableWidth / width, availableHeight / height);
      setExtent({ width: width * scale, height: height * scale });
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [width, height]);

  React.useLayoutEffect(() => {
    if (!requested || requested === consumed.current || !extent || !active || !boxes.some(({ id }) => id === requested.id)) return;
    consumed.current = requested;
    if (requested.trigger !== document.activeElement) return;
    setSelected(requested.id);
    if (requested.editText) setEditing(requested.id);
    else buttons.current.get(requested.id)?.focus({ preventScroll: true });
  }, [requested, extent, active, boxes]);

  React.useLayoutEffect(() => {
    composing.current = false;
    imeEscape.current = false;
    if (editingBox) input.current?.focus({ preventScroll: true });
    else if (returnTo.current) {
      buttons.current.get(returnTo.current)?.focus({ preventScroll: true });
      returnTo.current = null;
    }
  }, [editingBox]);
  React.useLayoutEffect(() => {
    if (!connector) {
      focusedConnector.current = false;
      return;
    }
    const target = buttons.current.get(available);
    if (target && !focusedConnector.current) {
      focusedConnector.current = true;
      target.focus({ preventScroll: true });
    }
  }, [connector, extent, available]);
  React.useEffect(() => {
    if (!active || (editing && !boxes.some(({ id }) => id === editing))) setEditing(null);
  }, [active, boxes, editing]);

  function start(box) {
    if (!box.paragraphs.length) return;
    setSelected(box.id);
    setEditing(box.id);
  }

  function finish(event, box) {
    event.preventDefault();
    event.stopPropagation();
    returnTo.current = box.id;
    setEditing(null);
  }

  function navigate(event, box, index) {
    if (event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.shiftKey || event.ctrlKey || event.metaKey) return;
    const next = { ArrowUp: index - 1, ArrowLeft: index - 1, ArrowDown: index + 1, ArrowRight: index + 1,
      Home: 0, End: objects.length - 1 }[event.key];
    if (event.key !== "Enter" && next === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Enter") {
      if (connector) connector.pick(box.id);
      else start(box);
    } else {
      buttons.current.get(objects[(next + objects.length) % objects.length]?.id)?.focus({ preventScroll: true });
    }
  }

  return <div ref={root} className="taoffice-ppt-canvas" data-testid="taoffice-ppt-canvas"
    data-connectors={connections.map(({ start, end }) => start + ":" + end).join(" ")}>
    {children}
    {extent && active && <div className="taoffice-ppt-canvas-objects" style={extent}>
      {objects.map((box, index) => {
        const text = box.paragraphs.map(({ id, text }) => draft.edits.get(id) ?? text).join(" ").trim();
        const objectLabel = box.paragraphs.length ? label("幻灯片文本框", "Slide text box") : label("幻灯片形状", "Slide shape");
        const name = objectLabel + " · " + (text || box.name || index + 1);
        const startChosen = connector?.start === box.id;
        const frame = draft.edits.get(shapeFrameKey(path, box.id)) ?? box.frame;
        const preview = transform.preview?.id === box.id ? transform.preview.frame : null;
        const modifier = platform === "macos" ? "⌥" : "Alt";
        const hint = startChosen ? label("连接器起点", "Connector start")
          : !connector && box.move ? name + " (" + label(modifier + "+方向键移动", modifier + "+Arrow to move") + ")" : name;
        const handle = label("缩放", "Resize") + " · " + (text || box.name || index + 1);
        return <div key={box.id} style={dimensions ? shapeFrameStyle(preview ?? frame, dimensions) : box.style}
          className="taoffice-ppt-canvas-box"
          data-editing={editingBox === box.id}
          data-dragging={!!preview}
          onKeyDown={(event) => {
            if (!preview || event.key !== "Escape") return;
            event.preventDefault();
            event.stopPropagation();
            transform.clear();
          }}
          onCompositionStartCapture={() => { composing.current = true; }}
          onCompositionEndCapture={() => { composing.current = false; }}
          onBlur={(event) => {
            if (editingBox === box.id && !event.currentTarget.contains(event.relatedTarget)) setEditing(null);
          }}>
          {editingBox === box.id ? box.paragraphs.map(({ id, text: original }, paragraph) => (
            <DocumentTextInput key={id} ref={paragraph === 0 ? input : undefined} as="textarea" rows={1}
              data-testid="taoffice-ppt-canvas-text" aria-label={label("文本框段落", "Text box paragraph") + " " + (paragraph + 1)}
              maxLength={MAX_SLIDE_TEXT} value={draft.edits.get(id) ?? original}
              onEdit={(value) => draft.edit(id, value.replace(/[\r\n\t]+/gu, " "), original)}
              onKeyDown={(event) => {
                if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) {
                  imeEscape.current = true;
                  return;
                }
                imeEscape.current = false;
                if (event.key === "Enter") event.preventDefault();
                if (event.key === "Escape") finish(event, box);
              }} onKeyUp={(event) => {
                // WebKitGTK can consume Escape's press while an editable
                // control is focused and still deliver its release.
                const consumedByIme = imeEscape.current;
                imeEscape.current = false;
                if (event.key === "Escape" && !consumedByIme && !composing.current
                  && !event.nativeEvent.isComposing && event.keyCode !== 229) finish(event, box);
              }} />
          )) : <><Button variant="ghost" className="taoffice-ppt-canvas-box-target" ref={(node) => {
            if (node) buttons.current.set(box.id, node);
            else buttons.current.delete(box.id);
          }} data-testid="taoffice-ppt-canvas-box" aria-label={name} tabIndex={box.id === available ? 0 : -1}
            aria-description={box.move || startChosen ? hint : undefined} data-taomni-tooltip={box.move || startChosen ? hint : undefined}
            data-connector-start={startChosen || undefined}
            data-picture={box.picture || undefined}
            data-shape-x={frame?.x} data-shape-y={frame?.y} data-shape-width={frame?.width} data-shape-height={frame?.height}
            data-movable={!connector && box.move || undefined} {...(!connector && box.move && transform.pointer(box, frame, false))}
            aria-pressed={connector ? startChosen : box.id === selected} onFocus={() => {
              setSelected(box.id);
              if (!connector) onSelect?.(box.id);
            }} onClick={() => {
              if (connector) connector.pick(box.id);
              else if (selected !== box.id) {
                setSelected(box.id);
                onSelect?.(box.id);
              }
            }}
            onDoubleClick={() => { if (!connector) start(box); }} onKeyDown={(event) => {
              if (connector || !box.move || !transform.nudge(event, box, frame, false)) navigate(event, box, index);
            }} />
            {!connector && box.id === selected && box.resize && <IconButton className="taomni-btn taoffice-ppt-canvas-resize"
              data-testid="taoffice-ppt-canvas-resize" label={handle}
              hint={handle + " (" + label("方向键", "Arrow keys") + ")"}
              aria-disabled={busy || undefined}
              {...transform.pointer(box, frame, true)} onKeyDown={(event) => {
                if (event.key === "Escape" && !transform.preview && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  event.stopPropagation();
                  buttons.current.get(box.id)?.focus({ preventScroll: true });
                } else transform.nudge(event, box, frame, true);
              }} />}
          </>}
        </div>;
      })}
    </div>}
  </div>;
}
