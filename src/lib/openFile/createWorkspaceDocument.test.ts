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

const { createWorkspaceDocument, newWorkspaceFileName, workspaceCreateType } = await import("./createWorkspaceDocument");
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
