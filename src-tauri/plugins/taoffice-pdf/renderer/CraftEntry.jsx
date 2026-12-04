import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";

export { createDocument } from "./createDocument.js";
export default craftViewer({ name: "PdfCraft", extension: "pdf" });
