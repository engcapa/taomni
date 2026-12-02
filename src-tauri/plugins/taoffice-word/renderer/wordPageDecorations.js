export function inheritWordReferences(previous, current) {
  const references = new Map(previous?.map((reference) => [reference.type, reference]));
  for (const reference of current ?? []) references.set(reference.type, reference);
  return [...references.values()];
}

export function wordPageDecorationType({ titlePage, alternate, firstOfSection, pageNumber }) {
  if (titlePage && firstOfSection) return "first";
  return alternate && pageNumber % 2 === 0 ? "even" : "default";
}
