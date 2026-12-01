import { NotebookPen } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_NOTES_TEXT } from "./presentationNotes.js";

export function SpeakerNotesToggle({ id, open, onToggle, label }) {
  const caption = label("备注", "Notes");
  const action = open ? label("隐藏演讲备注", "Hide speaker notes") : label("显示演讲备注", "Show speaker notes");
  return <Button variant="ghost" className="taoffice-ppt-zoom-button taoffice-ppt-notes-toggle"
    data-taomni-tooltip={action} aria-expanded={open} aria-controls={id} data-testid="taoffice-ppt-notes-toggle"
    onClick={onToggle}><NotebookPen size={14} aria-hidden="true" />{caption}</Button>;
}

export function SpeakerNotes({ id, open, note, value, editable, onEdit, label }) {
  const heading = label("演讲备注", "Speaker notes");
  const placeholder = label("为当前幻灯片添加演讲备注…", "Add speaker notes for this slide…");

  return <section id={id} hidden={!open} className="taoffice-ppt-notes" aria-label={heading}>
    <div className="taoffice-ppt-notes-body">
      <DocumentTextInput key={note.key} as="textarea" rows={1} aria-label={heading}
        className="taomni-input" data-testid="taoffice-ppt-notes-input"
        placeholder={editable ? placeholder : undefined} value={value}
        aria-describedby={editable ? undefined : id + "-reason"}
        readOnly={!editable} maxLength={MAX_NOTES_TEXT} onEdit={onEdit} />
      {!editable && <p id={id + "-reason"}>{label("此页的备注为只读。", "Notes for this slide are read only.")}</p>}
    </div>
  </section>;
}
