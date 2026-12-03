export function originalPages(count) {
  return Array.from({ length: count }, (_, index) => ({ number: index + 1, rotation: 0 }));
}

export function sameLayout(first, second) {
  return first.length === second.length && first.every(({ number, rotation }, index) =>
    number === second[index].number && rotation === second[index].rotation);
}

export const NO_DETACHED_PAGES = Object.freeze({ removed: [], split: [] });

export function detachPages(layout, detached, selected, operation) {
  const pivot = layout.findIndex(({ number }) => number === selected);
  if (pivot < 0 || layout.length < 2) return null;
  if (operation === "split") {
    if (pivot === 0 || detached.split.length) return null;
    const part = layout.slice(pivot);
    return { remaining: layout.slice(0, pivot), detached: { ...detached, split: part }, part };
  }
  const part = [layout[pivot]];
  const remaining = layout.filter(({ number }) => number !== selected);
  return { remaining, detached: { ...detached, removed: [...detached.removed, ...part] }, part };
}

export function changePageLayout(layout, pageNumber, action) {
  const index = layout.findIndex(({ number }) => number === pageNumber);
  const item = layout[index];
  if (!item) return layout;
  const next = layout.slice();
  if (action === "rotate" || action === "rotate-ccw") {
    const delta = action === "rotate-ccw" ? 270 : 90;
    next[index] = { ...item, rotation: (item.rotation + delta) % 360 };
  } else {
    const destination = index + (action === "earlier" ? -1 : 1);
    if (destination < 0 || destination >= next.length) return layout;
    [next[index], next[destination]] = [next[destination], next[index]];
  }
  return next;
}
