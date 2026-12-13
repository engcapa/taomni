import { afterEach, expect, it, vi } from "vitest";
import { saveModuleDocumentCopy } from "./mediaStream";

const { invokeMock, tauriRuntimeRef } = vi.hoisted(() => ({
  invokeMock: vi.fn<(...args: unknown[]) => Promise<string>>(async () => "/saved/export.pdf"),
  tauriRuntimeRef: { current: false },
}));

vi.mock("../runtime", () => ({ isTauriRuntime: () => tauriRuntimeRef.current }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

afterEach(() => {
  tauriRuntimeRef.current = false;
  invokeMock.mockClear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("uses only distinct PDF basenames for split and extract downloads and rejects reserved device names", async () => {
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: vi.fn() });
  const args = ["source", "plan.pdf", "taoffice-pdf", "1", Uint8Array.of(1)] as const;
  for (const pdfExportName of [
    "PLAN.pdf",
    "../part.pdf",
    "c:\\file.pdf",
    "dir/part.pdf",
    "part.exe",
    "CON.pdf",
    "nul.pdf",
    "COM1.pdf",
    "LPT9.sub.pdf",
    "bad\nname.pdf",
    "trailing.pdf ",
    ".pdf",
    "",
  ]) {
    await expect(saveModuleDocumentCopy(...args, { pdfExportName })).rejects.toThrow("Invalid PDF export name");
  }
  const pdfExportName = "plan (page 1).pdf";
  await expect(saveModuleDocumentCopy(...args, { pdfExportName })).resolves.toBe(pdfExportName);
  expect(click).toHaveBeenCalledTimes(1);
  expect(click.mock.contexts[0]).toHaveProperty("download", pdfExportName);
});

it("forwards distinct pdfExportName metadata in native x-document-copy headers", async () => {
  tauriRuntimeRef.current = true;
  const bytes = Uint8Array.of(37, 80, 68, 70, 45);
  await saveModuleDocumentCopy("/work/report.pdf", "report.pdf", "taoffice-pdf", "0.3.46", bytes, {
    pdfExportName: "report (page 1).pdf",
  });
  await saveModuleDocumentCopy("/work/report.pdf", "report.pdf", "taoffice-pdf", "0.3.46", bytes, {
    pdfExportName: "report (page 2).pdf",
  });

  expect(invokeMock).toHaveBeenCalledTimes(2);
  const firstMeta = JSON.parse(
    decodeURIComponent((invokeMock.mock.calls[0][2] as { headers: Record<string, string> }).headers["x-document-copy"]),
  );
  const secondMeta = JSON.parse(
    decodeURIComponent((invokeMock.mock.calls[1][2] as { headers: Record<string, string> }).headers["x-document-copy"]),
  );
  expect(firstMeta.pdfExportName).toBe("report (page 1).pdf");
  expect(secondMeta.pdfExportName).toBe("report (page 2).pdf");
  expect(firstMeta.pdfExportName).not.toBe(secondMeta.pdfExportName);

  // Non-PDF modules or conversion exports cannot supply pdfExportName.
  await expect(
    saveModuleDocumentCopy("/work/book.docx", "book.docx", "taoffice-word", "0.3.45", bytes, {
      extension: "pdf",
      pdfExportName: "book (page 1).pdf",
    }),
  ).rejects.toThrow("Invalid PDF export name");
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
