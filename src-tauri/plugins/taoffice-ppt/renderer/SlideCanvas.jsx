import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_SLIDE_TEXT } from "./slideText.js";

const { React } = globalThis.__taomniHost;

export function SlideCanvas({ width, height, active, boxes, draft, requested, label, children }) {
  const root = React.useRef(null);
  const input = React.useRef(null);
  const buttons = React.useRef(new Map());
  const consumed = React.useRef(null);
  const returnTo = React.useRef(null);
  const composing = React.useRef(false);
  const imeEscape = React.useRef(false);
  const [extent, setExtent] = React.useState(null);
  const [selected, setSelected] = React.useState(null);
  const [editing, setEditing] = React.useState(null);
  const available = boxes.some(({ id }) => id === selected) ? selected : boxes[0]?.id;
  const editingBox = active && boxes.some(({ id }) => id === editing) ? editing : null;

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
    setEditing(requested.id);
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
  React.useEffect(() => {
    if (!active || (editing && !boxes.some(({ id }) => id === editing))) setEditing(null);
  }, [active, boxes, editing]);

  function start(box) {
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
      Home: 0, End: boxes.length - 1 }[event.key];
    if (event.key !== "Enter" && next === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Enter") start(box);
    else buttons.current.get(boxes[(next + boxes.length) % boxes.length]?.id)?.focus({ preventScroll: true });
  }

  const objectLabel = label("幻灯片文本框", "Slide text box");
  return <div ref={root} className="taoffice-ppt-canvas">
    {children}
    {extent && active && <div className="taoffice-ppt-canvas-objects" style={extent}>
      {boxes.map((box, index) => {
        const text = box.paragraphs.map(({ id, text }) => draft.edits.get(id) ?? text).join(" ").trim();
        const name = objectLabel + " · " + (text || box.name || index + 1);
        return <div key={box.id} style={box.style} className="taoffice-ppt-canvas-box"
          data-editing={editingBox === box.id}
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
          )) : <Button variant="ghost" className="taoffice-ppt-canvas-box-target" ref={(node) => {
            if (node) buttons.current.set(box.id, node);
            else buttons.current.delete(box.id);
          }} data-testid="taoffice-ppt-canvas-box" aria-label={name} tabIndex={box.id === available ? 0 : -1}
            aria-pressed={box.id === selected} onFocus={() => setSelected(box.id)} onClick={() => setSelected(box.id)}
            onDoubleClick={() => start(box)} onKeyDown={(event) => navigate(event, box, index)} />}
        </div>;
      })}
    </div>}
  </div>;
}
