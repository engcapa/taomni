import Standard from "./WordViewer.jsx";
import { craftViewer } from "../../../crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx";

export { createDocument } from "./WordViewer.jsx";
export default craftViewer(Standard, { name: "WordCraft", extension: "docx" });
