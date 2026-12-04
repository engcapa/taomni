import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";
import CompatibilityWorkbook from "./CompatibilityWorkbook.jsx";

export { createDocument } from "./createDocument.js";
export default craftViewer({ name: "GridCraft", extension: "xlsx", compatibility: CompatibilityWorkbook });
