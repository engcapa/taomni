import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";
import { convertLegacyWorkbook } from "./legacyWorkbook.js";
import { workbookNeedsCopy } from "./workbookSavePolicy.js";

export { createDocument } from "./createDocument.js";
export default craftViewer({ name: "GridCraft", extension: "xlsx", convert: convertLegacyWorkbook, needsCopy: workbookNeedsCopy });
