import { originalValue } from "./pdfForms.js";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";

const { React } = globalThis.__taomniHost;
const { useId } = React;

export function PdfForms({ form, active, listOpen, onToggleList, onClose, onPage, label }) {
  const heading = useId();

  return <section aria-labelledby={heading} className="taoffice-pdf-form" data-testid="taoffice-pdf-form"
    onKeyDown={(event) => {
      if (!active || event.nativeEvent.isComposing || event.keyCode === 229) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    }}>
    <div className="taoffice-pdf-form-actions">
      <h3 id={heading}>{label("填写表单", "Fill form")}</h3>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-field-list"
        aria-expanded={listOpen} aria-controls={`${heading}-fields`} onClick={onToggleList}>
        {label("字段列表", "Field list")}
      </button>
      {form.canEdit && <button type="button" className="taomni-btn" disabled={!form.dirty || form.saving}
        data-testid="taoffice-pdf-save-copy" onClick={() => { void form.save({ copy: true }).catch(() => {}); }}>
        {label("保存副本…", "Save a copy…")}
      </button>}
      <button type="button" className="taomni-btn" onClick={onClose}>{label("关闭表单", "Close form")}</button>
    </div>
    {!form.fields.length ? <p role="status">{label("此 PDF 没有表单字段。", "This PDF has no form fields.")}</p>
      : !form.canEdit && <p role="status">{label("表单为只读", "This form is read-only")}</p>}
    <div id={`${heading}-fields`} className="taoffice-pdf-form-fields" hidden={!listOpen}>
      {listOpen && form.fields.map((field) => <div key={field.id} className="taoffice-pdf-form-row">
        <label><span title={field.name}>{field.name}</span><PdfFieldControl field={field} form={form} label={label} /></label>
        <button type="button" className="taomni-btn" onClick={() => onPage(field.sourcePage)}>
          {label(`第 ${field.visiblePage} 页`, `Page ${field.visiblePage}`)}
        </button>
      </div>)}
    </div>
  </section>;
}

export function PdfFieldControl({ field, form, label }) {
  const name = field.name;
  const value = form.values.get(name) ?? originalValue(field);
  const editable = form.canEdit && field.editable && !form.saving;
  const onChange = (next) => form.change(field, next);
  const testProps = { "data-field": name, "data-testid": "taoffice-pdf-form-field", "aria-label": name };
  const textProps = {
    ...testProps, className: "taomni-input", value, readOnly: !editable,
    maxLength: field.charLimit || 32767, onEdit: onChange,
  };
  switch (field.type) {
    case "checkbox":
      return <input {...testProps} type="checkbox" className="taomni-checkbox" disabled={!editable} checked={value}
        onChange={(event) => onChange(event.target.checked)} />;
    case "combobox":
    case "listbox":
      return <select {...testProps} className="taomni-input" disabled={!editable} value={value}
        onChange={(event) => onChange(event.target.value)}>
        <option value="">{label("请选择", "Select a value")}</option>
        {(field.items ?? []).filter((item) => item.exportValue !== "").map((item, index) =>
          <option key={index} value={item.exportValue}>{item.displayValue}</option>)}
      </select>;
    default:
      return field.multiline ? <DocumentTextInput {...textProps} as="textarea" rows={2} /> : <DocumentTextInput {...textProps} type="text" />;
  }
}
