import { PdfPage } from "./PdfPage.jsx";
import { PDF_PAGE_INSET } from "./pdfPageStrip.js";

export function PdfPageStrip({ strip, page, label, highlight, markup, tool, note, onMark, pageFields, formRevision }) {
  const width = strip.visible.reduce((largest, item) => Math.max(largest, item.width + PDF_PAGE_INSET * 2), strip.width);
  return <div className="taoffice-pdf-pages" style={{ width, height: strip.height }}>
    {strip.visible.map((item, index) => {
      const position = strip.first + index + 1;
      const current = position === page;
      const annotations = markup.get(item.number) ?? [];
      return <div key={item.number} className="taoffice-pdf-page-slot"
        style={{ top: item.top, width: item.width, height: item.height }}>
        {item.model?.page ? <PdfPage page={item.model.page} number={position} sourceNumber={item.number}
          scale={item.scale} rotation={item.angle} current={current} highlight={current ? highlight : ""}
          markup={{ tool: current ? tool : "", note, annotations, onAdd: (annotation) => onMark(item.number, annotation) }}
          pageFields={current ? pageFields : undefined} formRevision={formRevision} label={label} />
          : <p className="taoffice-pdf-page-status" role={item.model?.error ? "alert" : "status"}>
            {item.model?.error ?? label("正在读取页面…", "Reading page…")}
          </p>}
      </div>;
    })}
  </div>;
}
