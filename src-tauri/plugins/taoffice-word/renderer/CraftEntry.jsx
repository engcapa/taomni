import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";
import { convertLegacyWord } from "./legacyWord.js";

export { createDocument } from "./createDocument.js";
export default craftViewer({ name: "WordCraft", extension: "docx", convert: convertLegacyWord });
