import { PDFDocument, PageSizes } from "@cantoo/pdf-lib";

export async function createDocument(extension) {
  if (extension !== "pdf") throw new Error("Expected a PDF document.");
  const pdf = await PDFDocument.create();
  pdf.addPage(PageSizes.A4);
  return pdf.save({ useObjectStreams: false });
}
