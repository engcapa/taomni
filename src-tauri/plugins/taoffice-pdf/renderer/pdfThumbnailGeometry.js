const THUMBNAIL_WIDTH = 96;
const THUMBNAIL_HEIGHT = 112;

export function thumbnailScale(width, height, density = 1) {
  if (!Number.isFinite(width) || width <= 0 || !Number.isFinite(height) || height <= 0) return null;
  return Math.min(THUMBNAIL_WIDTH / width, THUMBNAIL_HEIGHT / height)
    * Math.max(1, Math.min(2, density || 1));
}

export function thumbnailTarget(key, page, count) {
  switch (key) {
    case "Home": return 1;
    case "End": return count;
    case "ArrowUp": return Math.max(1, page - 1);
    case "ArrowDown": return Math.min(count, page + 1);
    case "PageUp": return Math.max(1, page - 5);
    case "PageDown": return Math.min(count, page + 5);
    default: return null;
  }
}
