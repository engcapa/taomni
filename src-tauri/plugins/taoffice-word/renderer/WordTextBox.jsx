import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { wordTextBoxStyle } from "./wordTextBoxes.js";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";

const { React } = globalThis.__taomniHost;

export function WordTextBox({ box, paper, draft, selected, select, restoreBody, label, firstControl }) {
  const [editing, setEditing] = React.useState(false);
  const trigger = React.useRef(null);
  const input = React.useRef(null);
  const restoreTrigger = React.useRef(false);
  const name = label("文本框", "Text box");
  const values = box.paragraphs.map(({ id, text }) => draft.edits.get(id) ?? text);

  React.useLayoutEffect(() => {
    if (editing) input.current?.focus();
    else if (restoreTrigger.current) {
      restoreTrigger.current = false;
      trigger.current?.focus({ preventScroll: true });
    }
  }, [editing]);

  function start() {
    select();
    setEditing(true);
  }

  return <div className="taoffice-word-textbox" style={wordTextBoxStyle(box.geometry, paper)}
    data-testid="taoffice-word-textbox" data-selected={selected} data-editing={editing}
    onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) setEditing(false);
    }}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        const returned = restoreBody();
        restoreTrigger.current = editing && !returned;
        setEditing(false);
      }
    }}>
    {editing ? box.paragraphs.map((paragraph, index) => (
      <DocumentTextInput key={paragraph.id} ref={index === 0 ? input : undefined} as="textarea"
        rows={1} aria-label={name + " " + (index + 1)} data-testid="taoffice-word-textbox-paragraph"
        value={values[index]} maxLength={MAX_PARAGRAPH_LENGTH}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing && event.keyCode !== 229) event.preventDefault();
        }}
        onEdit={(text) => draft.edit(paragraph.id, text.replace(/[\r\n\t]+/gu, " "), paragraph.text)} />
    )) : <Button ref={(node) => {
      trigger.current = node;
      if (firstControl) firstControl.current = node;
    }} variant="ghost" className="taoffice-word-textbox-trigger" data-testid="taoffice-word-textbox-select"
      aria-label={values.join(" ").trim() ? name + " · " + values.join(" ") : name}
      aria-pressed={selected} onFocus={select} onClick={select} onDoubleClick={start}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        event.stopPropagation();
        start();
      }}>{values.join("\n")}</Button>}
  </div>;
}
