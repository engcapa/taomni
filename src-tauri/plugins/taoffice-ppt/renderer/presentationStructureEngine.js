import { initWasm, openPresentation } from "@betteroffice/pptx";

export async function editSlideStructure(wasm, bytes, { type, index, layout, name, picture }) {
  await initWasm(wasm);
  const deck = openPresentation(bytes);
  try {
    const { slides, widthEmu, heightEmu } = deck.snapshot();
    const slide = slides[index];
    if (!slide) throw new Error("The selected slide is no longer available.");
    if (type === "textBox") {
      const width = Math.round(widthEmu * 0.34);
      const height = Math.round(heightEmu * 0.16);
      deck.addTextBox(slide.id, { name, text: " ", style: { fontSizePt: 20 },
        rect: { x: Math.round((widthEmu - width) / 2), y: Math.round((heightEmu - height) / 2), width, height } });
    } else if (type === "shape") {
      const width = Math.round(widthEmu * 0.18);
      const height = Math.round(heightEmu * 0.16);
      const offset = slide.shapes.length % 5;
      deck.addShape(slide.id, { name, geometry: "rect", fill: "#4472C4",
        rect: { x: Math.round(widthEmu * (0.2 + offset * 0.05)), y: Math.round(heightEmu * (0.36 + offset * 0.03)),
          width, height } });
    } else if (type === "picture") {
      const scale = Math.min(widthEmu * 0.53 / picture.width, heightEmu * 0.55 / picture.height);
      const width = Math.max(1, Math.round(picture.width * scale));
      const height = Math.max(1, Math.round(picture.height * scale));
      deck.addPicture(slide.id, { name: picture.name, contentType: picture.contentType, mediaBase64: picture.mediaBase64,
        rect: { x: Math.round((widthEmu - width) / 2), y: Math.round((heightEmu - height) / 2), width, height } });
    } else if (type === "insert") {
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
