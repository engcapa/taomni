import { PdfWorkspaceDocument } from "./PdfWorkspaceDocument.jsx";

export { createDocument } from "./createDocument.js";

function StandalonePdf(props) {
  const { React } = globalThis.__taomniHost;
  const [surface, setSurface] = React.useState(null);
  return <>
    {surface && <PdfWorkspaceDocument {...props} pdfSurface={surface} />}
    <div ref={setSurface} className="min-h-0 flex-1" />
  </>;
}

export default function PdfViewer(props) {
  if (props.pdfSurface === null) return null;
  return props.pdfSurface ? <PdfWorkspaceDocument {...props} /> : <StandalonePdf {...props} />;
}
