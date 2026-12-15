import { beforeEach, describe, expect, it, vi } from "vitest";

const selectNewFilePath = vi.fn();
const localCreateEntry = vi.fn();
const openFile = vi.fn();
const createOfficeDocument = vi.fn();
const retry = vi.fn();
vi.mock("../appDialogs", () => ({ confirmAppDialog: (...args: unknown[]) => retry(...args) }));

vi.mock("../ipc/files", () => ({ selectNewFilePath: (...args: unknown[]) => selectNewFilePath(...args) }));
vi.mock("../explorer", () => ({ localCreateEntry: (...args: unknown[]) => localCreateEntry(...args) }));
vi.mock("./index", () => ({ openFile: (...args: unknown[]) => openFile(...args) }));
vi.mock("./documentCreation", async (original) => ({
  ...(await original<typeof import("./documentCreation")>()),
  createOfficeDocument: (...args: unknown[]) => createOfficeDocument(...args),
}));

const { createWorkspaceDocument, isAlreadyExistsError, newWorkspaceFileName, numberedFileNames, workspaceCreateType } =
  await import("./createWorkspaceDocument");
const label = (zh: string, en: string) => en || zh;
const bytes = Uint8Array.of(80, 75, 3, 4);

describe("createWorkspaceDocument", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    createOfficeDocument.mockResolvedValue(bytes);
    localCreateEntry.mockImplementation(async (dir: string, name: string) => `${dir}/${name}`);
    openFile.mockResolvedValue("tab-new");
  });

  it("maps each office workspace to the blank format it creates", () => {
    expect(workspaceCreateType("taoffice-excel")?.extension).toBe("xlsx");
    expect(workspaceCreateType("taoffice-word")?.extension).toBe("docx");
    expect(workspaceCreateType("taoffice-ppt")?.extension).toBe("pptx");
    expect(workspaceCreateType("taoffice-video")).toBeUndefined();
    expect(newWorkspaceFileName("xlsx", label)).toBe("New Excel workbook.xlsx");
  });

  it("creates the file exclusively and opens it in a new workspace tab", async () => {
    selectNewFilePath.mockResolvedValue("/home/u/docs/report");
    const trigger = document.body.appendChild(document.createElement("button"));
    const path = await createWorkspaceDocument("taoffice-excel", trigger, () => true, label,
      { nearPath: "/home/u/docs/benchi-openapi.xlsx" });
    expect(selectNewFilePath).toHaveBeenCalledWith(expect.objectContaining({
      defaultName: "New Excel workbook.xlsx", nearPath: "/home/u/docs/benchi-openapi.xlsx",
      filter: { name: "Excel", extensions: ["xlsx"] },
    }));
    expect(createOfficeDocument).toHaveBeenCalledWith("xlsx", label);
    expect(localCreateEntry).toHaveBeenCalledWith("/home/u/docs", "report.xlsx", false, bytes);
    expect(openFile).toHaveBeenCalledWith("/home/u/docs/report.xlsx", {
      context: "document-workspace", workspaceId: undefined, mode: "taoffice", stillCurrent: expect.any(Function),
    });
    expect(path).toBe("/home/u/docs/report.xlsx");
    trigger.remove();
  });

  it("routes a blank Office file back to the invoking Explorer viewer", async () => {
    selectNewFilePath.mockResolvedValue("/work/book.xlsx");
    const trigger = document.createElement("button");
    await createWorkspaceDocument("taoffice-excel", trigger, () => true, label, { host: "explorer" });
    expect(openFile).toHaveBeenCalledWith("/work/book.xlsx",
      expect.objectContaining({ host: "explorer", mode: "taoffice", stillCurrent: expect.any(Function) }));
  });

  it("retries the actual published path without creating a second file", async () => {
    selectNewFilePath.mockResolvedValue("/w/New Word document.docx");
    localCreateEntry.mockResolvedValue("/w/New Word document (2).docx");
    openFile.mockRejectedValueOnce(new Error("not ready"));
    retry.mockResolvedValueOnce(true);
    const trigger = document.body.appendChild(document.createElement("button"));
    await createWorkspaceDocument("taoffice-word", trigger, () => true, label, { workspaceId: "ws-1" });
    expect(localCreateEntry).toHaveBeenCalledWith("/w", "New Word document.docx", false, bytes);
    expect(localCreateEntry).toHaveBeenCalledOnce();
    expect(retry).toHaveBeenCalledWith(expect.objectContaining({ message: "/w/New Word document (2).docx\nnot ready" }));
    expect(openFile).toHaveBeenCalledTimes(2);
    expect(openFile).toHaveBeenLastCalledWith("/w/New Word document (2).docx", {
      context: "workspace-file", workspaceId: "ws-1", mode: "taoffice", stillCurrent: expect.any(Function),
    });
    trigger.remove();
  });

  it("never opens an existing document after exclusive creation fails", async () => {
    selectNewFilePath.mockResolvedValue("/w/existing.xlsx");
    localCreateEntry.mockRejectedValueOnce(new Error("already exists"));
    const trigger = document.body.appendChild(document.createElement("button"));
    await expect(createWorkspaceDocument("taoffice-excel", trigger, () => true, label)).rejects.toThrow("already exists");
    expect(retry).not.toHaveBeenCalled();
    expect(openFile).not.toHaveBeenCalled();
    trigger.remove();
  });

  it("retries with a numbered name when exclusive creation reports already_exists", async () => {
    selectNewFilePath.mockResolvedValue("/w/New Word document.docx");
    localCreateEntry
      .mockRejectedValueOnce("already_exists: create new file /w/New Word document.docx: File exists (os error 17)")
      .mockResolvedValueOnce("/w/New Word document (2).docx");
    const trigger = document.body.appendChild(document.createElement("button"));
    const path = await createWorkspaceDocument("taoffice-word", trigger, () => true, label, { workspaceId: "ws-1" });
    expect(localCreateEntry).toHaveBeenNthCalledWith(1, "/w", "New Word document.docx", false, bytes);
    expect(localCreateEntry).toHaveBeenNthCalledWith(2, "/w", "New Word document (2).docx", false, bytes);
    expect(openFile).toHaveBeenCalledWith("/w/New Word document (2).docx", { context: "workspace-file", workspaceId: "ws-1", mode: "taoffice", stillCurrent: expect.any(Function) });
    expect(path).toBe("/w/New Word document (2).docx");
    trigger.remove();
  });

  it("rethrows other creation failures without opening a tab", async () => {
    selectNewFilePath.mockResolvedValue("/w/report.docx");
    localCreateEntry.mockRejectedValueOnce("permission_denied: create new file /w/report.docx: Permission denied (os error 13)");
    const trigger = document.body.appendChild(document.createElement("button"));
    await expect(createWorkspaceDocument("taoffice-word", trigger, () => true, label))
      .rejects.toThrow("permission_denied: create new file /w/report.docx");
    expect(localCreateEntry).toHaveBeenCalledTimes(1);
    expect(openFile).not.toHaveBeenCalled();
    trigger.remove();
  });

  it("stops retrying names when the workspace changes during exclusive creation", async () => {
    selectNewFilePath.mockResolvedValue("/w/a.xlsx");
    let active = true;
    localCreateEntry.mockImplementationOnce(async () => {
      active = false;
      throw new Error("already_exists: a.xlsx");
    });
    await createWorkspaceDocument("taoffice-excel", document.createElement("button"), () => active, label);
    expect(localCreateEntry).toHaveBeenCalledOnce();
    expect(openFile).not.toHaveBeenCalled();
  });

  it("reports exhaustion without opening an existing file or regenerating its content", async () => {
    selectNewFilePath.mockResolvedValue("/w/v1.report.xlsx");
    localCreateEntry.mockRejectedValue("already_exists: occupied");
    await expect(createWorkspaceDocument("taoffice-excel", document.createElement("button"), () => true, label))
      .rejects.toThrow("Too many files");
    expect(createOfficeDocument).toHaveBeenCalledOnce();
    expect(localCreateEntry).toHaveBeenCalledTimes(99);
    expect(localCreateEntry).toHaveBeenLastCalledWith("/w", "v1.report (99).xlsx", false, bytes);
    expect(openFile).not.toHaveBeenCalled();
  });

  it("numbers a taken name through (99) and keeps the extension", () => {
    const names = numberedFileNames("Report final.xlsx");
    expect(names[0]).toBe("Report final.xlsx");
    expect(names[1]).toBe("Report final (2).xlsx");
    expect(names[98]).toBe("Report final (99).xlsx");
    expect(names).toHaveLength(99);
    expect(numberedFileNames("notes", 3)).toEqual(["notes", "notes (2)", "notes (3)"]);
  });

  it("recognises the native already_exists prefix on strings and errors", () => {
    expect(isAlreadyExistsError("already_exists: create new file /w/a.docx: File exists (os error 17)")).toBe(true);
    expect(isAlreadyExistsError(new Error("already_exists: create new file"))).toBe(true);
    expect(isAlreadyExistsError("not_found: create new file /w/a.docx")).toBe(false);
    expect(isAlreadyExistsError("permission_denied: already_exists")).toBe(false);
  });

  it("does nothing when the dialog is cancelled or the workspace changed", async () => {
    const trigger = document.body.appendChild(document.createElement("button"));
    selectNewFilePath.mockResolvedValue(null);
    await createWorkspaceDocument("taoffice-ppt", trigger, () => true, label);
    selectNewFilePath.mockResolvedValue("/w/deck.pptx");
    let live = true;
    selectNewFilePath.mockImplementationOnce(async () => { live = false; return "/w/deck.pptx"; });
    await createWorkspaceDocument("taoffice-ppt", trigger, () => live, label);
    expect(createOfficeDocument).not.toHaveBeenCalled();
    expect(localCreateEntry).not.toHaveBeenCalled();
    expect(openFile).not.toHaveBeenCalled();
    trigger.remove();
  });

  it("reports workspaces without a blank format", async () => {
    const trigger = document.createElement("button");
    await expect(createWorkspaceDocument("taoffice-video", trigger, () => true, label))
      .rejects.toThrow("This workspace cannot create files.");
  });
});
