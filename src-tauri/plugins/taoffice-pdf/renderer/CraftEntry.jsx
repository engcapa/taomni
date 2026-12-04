import { PdfWorkspaceDocument } from "./PdfWorkspaceDocument.jsx";
import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";

export { createDocument } from "./createDocument.js";
const StandalonePdf = craftViewer({ name: "PdfCraft", extension: "pdf" });
export default function PdfViewer(props) {
  return props.pdfSurface ? <PdfWorkspaceDocument {...props} /> : <StandalonePdf {...props} />;
}
