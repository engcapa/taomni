import { afterEach, expect, it, vi } from "vitest";
import { saveModuleDocumentCopy } from "./mediaStream";

vi.mock("../runtime", () => ({ isTauriRuntime: () => false }));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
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
