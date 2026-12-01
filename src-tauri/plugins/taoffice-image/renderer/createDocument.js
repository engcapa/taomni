export async function createDocument(extension) {
  if (extension !== "png" && extension !== "jpg") throw new Error("Expected a PNG or JPEG image.");
  const canvas = document.createElement("canvas");
  canvas.width = 1024;
  canvas.height = 768;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("The image canvas is unavailable.");
  if (extension === "jpg") {
    context.fillStyle = "#fff";
    context.fillRect(0, 0, canvas.width, canvas.height);
  }
  const mime = extension === "png" ? "image/png" : "image/jpeg";
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, mime, 0.92));
  if (blob?.type !== mime) throw new Error("The image format could not be encoded.");
  return new Uint8Array(await blob.arrayBuffer());
}
