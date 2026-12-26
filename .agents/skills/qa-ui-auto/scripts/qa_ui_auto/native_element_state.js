// Read-only observation; no scrolling, focus, events or access to app state.
(function nativeElementState(el) {
  if (!el) return { found: false, visible: false };
  for (let parent = el.parentElement; parent; parent = parent.parentElement) {
    if (parent.localName !== "details" || parent.open) continue;
    // Only the first direct summary is rendered by a closed disclosure.
    // A retained box is not evidence of visibility in native webviews.
    const summary = Array.from(parent.children).find(child => child.localName === "summary");
    if (!summary || !summary.contains(el)) return { found: true, visible: false };
  }
  const rect = el.getBoundingClientRect(), visibility = getComputedStyle(el).visibility;
  return { found: true, visible: rect.width > 0 && rect.height > 0 && visibility !== "hidden" && visibility !== "collapse" };
})
