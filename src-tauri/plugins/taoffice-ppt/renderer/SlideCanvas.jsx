import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { SlideParagraphInput } from "./SlideParagraphInput.jsx";
import { slideParagraphAlignmentKey } from "./slideParagraphAlignment.js";
import { slideListMarkers } from "./slideParagraphList.js";
import { slideEditText } from "./slideTextFormat.js";
import { editShapeFrame, shapeFrameKey, shapeFrameStyle } from "./presentationTransforms.js";
import { useCanvasTransform } from "./useCanvasTransform.js";

const { React } = globalThis.__taomniHost;

export function SlideCanvas({ extent, active, boxes, draft, requested, label, dimensions, path, busy, platform,
  connector, connections = [], onSelect, onEditing, textCommands, children }) {
  const input = React.useRef(null);
  const textClick = React.useRef(null);
  const buttons = React.useRef(new Map());
  const consumed = React.useRef(null);
  const returnTo = React.useRef(null);
  const focusedConnector = React.useRef(false);
  const [selected, setSelected] = React.useState(null);
  const [editing, setEditing] = React.useState(null);
  const objects = connector ? boxes.filter(({ connectable }) => connectable)
    : boxes.filter(({ paragraphs, move, resize }) => paragraphs.length || move || resize);
  const available = objects.some(({ id }) => id === selected) ? selected : objects[0]?.id;
  const editingBox = active && !connector && objects.some(({ id }) => id === editing) ? editing : null;
  React.useLayoutEffect(() => {
    if (!editingBox) return;
    onEditing?.({ path, id: editingBox });
    return () => onEditing?.(null);
  }, [editingBox, path, onEditing]);
  const transform = useCanvasTransform({ dimensions, extent, revision: draft.revision, active, busy: busy || Boolean(connector),
    commit: dimensions && ((box, frame) => editShapeFrame(draft, path, box, frame)),
  });

  React.useLayoutEffect(() => {
    if (!requested || requested === consumed.current || !active || !boxes.some(({ id }) => id === requested.id)) return;
    consumed.current = requested;
    if (requested.trigger !== document.activeElement) return;
    setSelected(requested.id);
    if (requested.editText) setEditing(requested.id);
    else buttons.current.get(requested.id)?.focus({ preventScroll: true });
  }, [requested, active, boxes]);

  React.useLayoutEffect(() => {
    if (editingBox && input.current) {
      const point = textClick.current;
      textClick.current = null;
      const owner = input.current.ownerDocument;
      const field = point && owner.elementFromPoint(point.x, point.y)?.closest('[contenteditable="true"]');
      const target = field && input.current.closest(".taoffice-ppt-canvas-box").contains(field) ? field : input.current;
      target.focus({ preventScroll: true });
      if (point) {
        const caret = owner.caretPositionFromPoint?.(point.x, point.y);
        const range = caret ? null : owner.caretRangeFromPoint?.(point.x, point.y);
        const node = caret?.offsetNode ?? range?.startContainer;
        if (node && target.contains(node)) owner.getSelection()?.collapse(node, caret?.offset ?? range.startOffset);
      }
    }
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
  }, [connector, available]);
  React.useEffect(() => {
    if (!active || (editing && !boxes.some(({ id }) => id === editing))) setEditing(null);
  }, [active, boxes, editing]);

  const staysInEditor = (box, target) => {
    if (!target) return false;
    if (box.contains(target)) return true;
    const ribbon = target.closest?.('[data-testid="taoffice-ppt-ribbon"]');
    return Boolean(textCommands?.ownsFocus(target) || ribbon && box.closest(".taoffice-ppt-content")?.contains(ribbon));
  };

  const popupOwnsFocus = textCommands?.ownsFocus;
  React.useLayoutEffect(() => {
    const control = input.current;
    const box = control?.closest(".taoffice-ppt-canvas-box");
    if (!editingBox || !box) return;
    const owner = box.ownerDocument;
    function leave(event) {
      if (!staysInEditor(box, event.target)) setEditing(null);
    }
    owner.addEventListener("focusin", leave);
    return () => owner.removeEventListener("focusin", leave);
  }, [editingBox, popupOwnsFocus]);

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

  return <div className="taoffice-ppt-canvas" data-testid="taoffice-ppt-canvas"
    data-connectors={connections.map(({ start, end }) => start + ":" + end).join(" ")}>
    {children}
    {active && <div className="taoffice-ppt-canvas-objects">
      {objects.map((box, index) => {
        const text = box.paragraphs.map((paragraph) => slideEditText(paragraph, draft.edits.get(paragraph.id))).join(" ").trim();
        const objectLabel = box.picture ? label("幻灯片图片", "Slide picture")
          : box.paragraphs.length ? label("幻灯片文本框", "Slide text box") : label("幻灯片形状", "Slide shape");
        const name = objectLabel + " · " + (text || box.name || index + 1);
        const startChosen = connector?.start === box.id;
        const frame = draft.edits.get(shapeFrameKey(path, box.id)) ?? box.frame;
        const preview = transform.preview?.id === box.id ? transform.preview.frame : null;
        const modifier = platform === "macos" ? "⌥" : "Alt";
        const hint = startChosen ? label("连接器起点", "Connector start")
          : !connector && box.move ? name + " (" + label(modifier + "+方向键移动", modifier + "+Arrow to move") + ")" : name;
        const handle = label("缩放", "Resize") + " · " + (text || box.name || index + 1);
        const markers = editingBox === box.id ? slideListMarkers(box.paragraphStyles, draft.edits) : [];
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
          onBlur={(event) => {
            if (editingBox === box.id && !staysInEditor(event.currentTarget, event.relatedTarget)) setEditing(null);
          }}>
          {editingBox === box.id ? box.paragraphs.map((paragraph, index) => (
            <SlideParagraphInput key={paragraph.id} inputRef={index === 0 ? input : undefined}
              paragraph={paragraph} value={draft.edits.get(paragraph.id)} platform={platform} textCommands={textCommands}
              alignment={draft.edits.get(slideParagraphAlignmentKey(paragraph.id))
                ?? box.paragraphStyles?.get(paragraph.id)?.alignment ?? paragraph.properties?.alignment}
              typography={box.paragraphStyles?.get(paragraph.id)?.typography}
              listMarker={markers[index]}
              label={label("文本框段落", "Text box paragraph") + " " + (index + 1)}
              scale={dimensions ? extent?.width * 9525 / dimensions.widthEmu : undefined}
              onEdit={(value) => draft.edit(paragraph.id, value, paragraph.text)}
              onEscape={(event) => finish(event, box)} />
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
            }} onClick={(event) => {
              if (connector) connector.pick(box.id);
              else if (!busy && event.detail > 0 && box.paragraphs.length && transform.dragged.current !== event.currentTarget) {
                const rect = event.currentTarget.getBoundingClientRect();
                const edge = Math.min(event.clientX - rect.left, rect.right - event.clientX, event.clientY - rect.top, rect.bottom - event.clientY);
                if (edge > 3) {
                  textClick.current = { x: event.clientX, y: event.clientY };
                  start(box);
                }
              }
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
