import Standard from "./PresentationViewer.jsx";
import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";

export { createDocument } from "./PresentationViewer.jsx";
export default craftViewer(Standard, { name: "DeckCraft", extension: "pptx" });
