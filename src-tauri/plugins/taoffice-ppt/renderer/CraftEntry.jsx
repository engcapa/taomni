import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";
import { convertLegacyPresentation } from "./legacyPresentation.js";

export { createDocument } from "./createPresentation.js";
export default craftViewer({ name: "DeckCraft", extension: "pptx", convert: convertLegacyPresentation });
