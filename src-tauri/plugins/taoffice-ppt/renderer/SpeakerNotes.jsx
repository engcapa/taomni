import { ChevronDown, ChevronUp } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_NOTES_TEXT } from "./presentationNotes.js";

const { React } = globalThis.__taomniHost;

export function SpeakerNotes({ note, value, editable, onEdit, label }) {
  const id = React.useId();
  const [open, setOpen] = React.useState(true);
  const heading = label("演讲备注", "Speaker notes");
  const placeholder = label("为当前幻灯片添加演讲备注…", "Add speaker notes for this slide…");

  return <section className="taoffice-ppt-notes" aria-label={heading}>
    <Button variant="ghost" aria-expanded={open} aria-controls={id} data-testid="taoffice-ppt-notes-toggle"
      onClick={() => setOpen((visible) => !visible)}>
      {open ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronUp size={14} aria-hidden="true" />}
      {heading}
    </Button>
    <div id={id} hidden={!open} className="taoffice-ppt-notes-body">
      <DocumentTextInput key={note.key} as="textarea" rows={2} aria-label={heading}
        className="taomni-input" data-testid="taoffice-ppt-notes-input"
        placeholder={editable ? placeholder : undefined} value={value}
        aria-describedby={editable ? undefined : id + "-reason"}
        readOnly={!editable} maxLength={MAX_NOTES_TEXT} onEdit={onEdit} />
      {!editable && <p id={id + "-reason"}>{label("此页的备注为只读。", "Notes for this slide are read only.")}</p>}
    </div>
  </section>;
}
