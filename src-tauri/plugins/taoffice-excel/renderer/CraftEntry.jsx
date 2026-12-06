import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";
import CompatibilityWorkbook from "./CompatibilityWorkbook.jsx";
import { workbookNeedsCopy } from "./workbookSavePolicy.js";

export { createDocument } from "./createDocument.js";
export default craftViewer({ name: "GridCraft", extension: "xlsx", compatibility: CompatibilityWorkbook, needsCopy: workbookNeedsCopy });
