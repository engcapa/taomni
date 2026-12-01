export const MAX_CANVAS_PIXELS = 16 * 1024 * 1024;

export function pageNumber(value, count) {
  const number = Number(value);
  return /^\d+$/.test(value.trim()) && Number.isSafeInteger(number) && number >= 1 && number <= count
    ? number : null;
}

export function fitPageScale(width, availableWidth) {
  return Math.min(1.5, Math.max(0.2, (availableWidth - 32) / width));
}

export function canvasScale(width, height, deviceScale) {
  return Math.min(deviceScale, 8192 / Math.max(width, height), Math.sqrt(MAX_CANVAS_PIXELS / (width * height)));
}

export function widgetBounds(viewport, rect) {
  if (!Array.isArray(rect) || rect.length !== 4 || !rect.every(Number.isFinite)) return null;
  const [leftEdge, bottomEdge, rightEdge, topEdge] = rect;
  const [x1, y1] = viewport.convertToViewportPoint(leftEdge, bottomEdge);
  const [x2, y2] = viewport.convertToViewportPoint(rightEdge, topEdge);
  const left = Math.max(0, Math.min(x1, x2));
  const top = Math.max(0, Math.min(y1, y2));
  const width = Math.min(viewport.width, Math.max(x1, x2)) - left;
  const height = Math.min(viewport.height, Math.max(y1, y2)) - top;
  return width > 0 && height > 0 ? { left, top, width, height } : null;
}

export const MIN_PAGE_SCALE = 0.2;
export const MAX_PAGE_SCALE = 4;

export function stepPageScale(current, direction) {
  const scale = direction > 0 ? current * 1.25 : current / 1.25;
  return Number(Math.max(MIN_PAGE_SCALE, Math.min(MAX_PAGE_SCALE, scale)).toFixed(3));
}
