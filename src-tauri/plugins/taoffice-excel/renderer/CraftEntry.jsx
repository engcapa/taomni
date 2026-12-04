import Standard from "./ExcelViewer.jsx";
import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";

export { createDocument } from "./ExcelViewer.jsx";
export default craftViewer(Standard, { name: "GridCraft", extension: "xlsx" });
