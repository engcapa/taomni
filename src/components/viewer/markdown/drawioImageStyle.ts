import { getLocale } from "../../../lib/i18n";

export { sanitizeDrawioStyle } from "../../../../src-tauri/crates/taomni-plugin-api/frontend/drawio/drawioImageStyle";

export function drawioMissingImagesMessage(count: number): string {
  if (getLocale() === "zh-CN") return `${count} 张图片无法离线显示，原始引用已保留。`;
  return count === 1 ? "1 image unavailable offline. Original reference preserved."
    : `${count} images unavailable offline. Original references preserved.`;
}
