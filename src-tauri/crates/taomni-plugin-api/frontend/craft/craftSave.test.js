import { expect, it, vi } from "vitest";
import { craftSaveTarget, writeCraftSnapshot } from "./craftSave.js";

it.each(["docx", "xlsx", "pptx"])("saves the opened %s through its document lease and keeps Save As explicit", async (extension) => {
  const source = { extension, name: "report." + extension, saveCopy: vi.fn(), saveOriginal: vi.fn() };
  const event = { name: source.name, bytes: new Uint8Array([80, 75]).buffer };
  expect(craftSaveTarget(source, { extension }, event)).toBe("original");
  const snapshot = { ...event, target: "original", revision: 1, requestId: crypto.randomUUID() };
  source.saveOriginal.mockResolvedValue({ revision: 1, requestId: snapshot.requestId });
  await expect(writeCraftSnapshot(source, snapshot)).resolves.toBe(source.name);
  expect(source.saveCopy).not.toHaveBeenCalled();
  expect(craftSaveTarget(source, { extension }, { ...event, saveAs: true })).toBe("copy");
  expect(craftSaveTarget({ ...source, extension: "legacy" }, { extension }, event)).toBe("copy");
  expect(() => craftSaveTarget({ ...source, saveOriginal: undefined }, { extension }, event)).toThrow("unavailable");
  expect(() => craftSaveTarget({ ...source, readOnly: true }, { extension }, event)).toThrow("read-only");
  source.saveOriginal.mockRejectedValue(new Error("conflict: file changed"));
  await expect(writeCraftSnapshot(source, snapshot)).rejects.toThrow("conflict");
  source.saveOriginal.mockResolvedValue({ revision: 1, requestId: "other" });
  await expect(writeCraftSnapshot(source, snapshot)).rejects.toThrow("confirm");
});
