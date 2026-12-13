import { afterEach, expect, it, vi } from "vitest";
import { saveModuleDocumentCopy } from "./mediaStream";

vi.mock("../runtime", () => ({ isTauriRuntime: () => false }));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("uses only distinct PDF basenames for split and extract downloads", async () => {
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: vi.fn() });
  const args = ["source", "plan.pdf", "taoffice-pdf", "1", Uint8Array.of(1)] as const;
  for (const pdfExportName of ["PLAN.pdf", "../part.pdf", "c:\\file.pdf", "part.exe", ""]) {
    await expect(saveModuleDocumentCopy(...args, { pdfExportName })).rejects.toThrow("Invalid PDF export name");
  }
  const pdfExportName = "plan (page 1).pdf";
  await expect(saveModuleDocumentCopy(...args, { pdfExportName })).resolves.toBe(pdfExportName);
  expect(click).toHaveBeenCalledTimes(1);
  expect(click.mock.contexts[0]).toHaveProperty("download", pdfExportName);
});

it.each([
  ["excel", "XLS", "xlsx"], ["excel", "xlsb", "xlsx"], ["excel", "oDs", "xlsx"],
  ["word", "DOC", "docx"], ["word", "odt", "docx"], ["word", "rtf", "docx"],
  ["ppt", "PPT", "pptx"], ["ppt", "odp", "pptx"],
])("downloads %s imports from %s as %s without changing PDF export", async (module, ext, target) => {
  const clicked: string[] = [];
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    clicked.push(this.download);
  });
  vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: vi.fn() });
  const args = ["source", "plan.v1." + ext, "taoffice-" + module, "1", Uint8Array.of(1)] as const;
  const name = "plan.v1 - copy." + target;
  await expect(saveModuleDocumentCopy(...args)).resolves.toBe(name);
  await expect(saveModuleDocumentCopy(...args, { extension: "pdf" })).resolves.toBe("plan.v1 - copy.pdf");
  expect(clicked).toEqual([name, "plan.v1 - copy.pdf"]);
});
