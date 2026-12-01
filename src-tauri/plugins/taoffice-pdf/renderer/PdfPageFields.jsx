import { PdfFieldControl } from "./PdfForms.jsx";
import { widgetBounds } from "./pdfGeometry.js";

const { React } = globalThis.__taomniHost;

export function PdfPageFields({ layout, form, sourceNumber, onClose, label }) {
  const { page, viewport } = layout;
  const [annotations, setAnnotations] = React.useState(null);
  React.useEffect(() => {
    let cancelled = false;
    page.getAnnotations({ intent: "display" }).then((entries) => {
      if (!cancelled) setAnnotations({ page, entries });
    }).catch(() => {
      if (!cancelled) setAnnotations({ page, entries: [] });
    });
    return () => { cancelled = true; };
  }, [page]);

  if (annotations?.page !== page) return null;
  const fields = new Map();
  for (const field of form.fields) {
    for (const widget of field.widgets) {
      if (!widget.hidden && widget.page + 1 === sourceNumber) fields.set(widget.id, field);
    }
  }
  return <div className="taoffice-pdf-page-fields" data-testid="taoffice-pdf-page-fields"
    role="group" aria-label={label("页内表单字段", "Form fields on this page")}
    onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }}>
    {annotations.entries.map(({ id, rect }) => {
      const field = fields.get(id);
      const bounds = field && widgetBounds(viewport, rect);
      return bounds && <div key={id} className="taoffice-pdf-page-field" style={bounds}>
        <PdfFieldControl field={field} form={form} label={label} />
      </div>;
    })}
  </div>;
}
