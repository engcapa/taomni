import { PdfFieldControl } from "./PdfForms.jsx";
import { widgetBounds } from "./pdfGeometry.js";

const { React } = globalThis.__taomniHost;

export function PdfPageFields({ layout, form, sourceNumber, onFocus, onClose, label }) {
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

  const fields = React.useMemo(() => {
    if (annotations?.page !== page) return [];
    const widgets = new Map();
    for (const field of form.fields) {
      if (!field.editable) continue;
      for (const widget of field.widgets) {
        if (widget.editable && !widget.hidden && widget.page + 1 === sourceNumber) widgets.set(widget.id, field);
      }
    }
    return annotations.entries.flatMap(({ id, rect, defaultAppearanceData }) => {
      const field = widgets.get(id);
      if (!field) return [];
      const bounds = widgetBounds(viewport, rect);
      if (!bounds) return [];
      const fontSize = defaultAppearanceData?.fontSize;
      const size = Number.isFinite(fontSize) && fontSize > 0
        ? Math.min(fontSize * viewport.scale * page.userUnit, bounds.height) : undefined;
      return [{ id, field, style: { ...bounds, fontSize: size } }];
    });
  }, [annotations, page, viewport, sourceNumber, form.fields]);
  if (fields.length === 0) return null;
  return <div className="taoffice-pdf-page-fields" data-testid="taoffice-pdf-page-fields"
    role="group" aria-label={label("页内表单字段", "Form fields on this page")}
    onFocus={onFocus}
    onClick={onFocus}
    onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }}>
    {fields.map(({ id, field, style }) => <div key={id} className="taoffice-pdf-page-field" style={style}>
      <PdfFieldControl field={field} form={form} label={label} />
    </div>)}
  </div>;
}
