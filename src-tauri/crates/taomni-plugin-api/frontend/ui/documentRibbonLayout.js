export function countFittingRibbonGroups(available, widths) {
  let count = 0;
  for (const width of widths) {
    if (width > available) break;
    available -= width;
    count += 1;
  }
  return count;
}
