import { initWasm, openPresentation } from "@betteroffice/pptx";

export async function editSlideStructure(wasm, bytes, { type, index, layout }) {
  await initWasm(wasm);
  const deck = openPresentation(bytes);
  try {
    const { slides } = deck.snapshot();
    const slide = slides[index];
    if (!slide) throw new Error("The selected slide is no longer available.");
    if (type === "insert") {
      if (!deck.layouts().some(({ id }) => id === layout)) throw new Error("The slide layout is unavailable.");
      deck.insertSlide(index + 1, layout);
    } else if (type === "duplicate") {
      deck.duplicateSlide(slide.id, index + 1);
    } else if (type === "delete" && slides.length > 1) {
      deck.deleteSlide(slide.id);
    } else {
      throw new Error("Keep at least one slide in the presentation.");
    }
    return deck.save();
  } finally {
    deck.dispose();
  }
}
