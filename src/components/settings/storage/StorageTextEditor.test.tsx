import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { storage, type Revision, type Space } from "../../../lib/storage";
import { StorageTextEditor } from "./StorageTextEditor";
import { decodeText, encodeText } from "./editorText";

vi.mock("../../notepad/NotepadCodeMirrorPane", () => ({
  NotepadCodeMirrorPane: ({ content, readOnly, onChange }: { content: string; readOnly: boolean; onChange: (v: string) => void }) =>
    <textarea data-testid="test-text" value={content} readOnly={readOnly} onChange={(e) => onChange(e.target.value)} />,
}));

const space: Space = { id: "vault", available: true, connection: "conn", protection: "encrypted", folder: "root" };
const version: Revision = {
  id: "revision", object: "id", path: "index.txt", parents: [], size: 8, deleted: false,
  created: 1, change: { kind: "save" }, writer: "a",
};
const target = document.createElement("button");
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it("preserves BOM and mixed endings on an unchanged round trip", () => {
  for (const value of ["", "\uFEFFone\r\n二\rthree\n", "🌱\n"]) {
    const decoded = decodeText(value);
    expect(encodeText(decoded, decoded.content)).toBe(value);
  }
});

it("pins the source revision, preserves the buffer on stale save and offers a new object", async () => {
  setLocale("en");
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  vi.spyOn(storage, "readText").mockResolvedValue("\uFEFFtitle\r\nline");
  const save = vi.spyOn(storage, "saveText").mockRejectedValueOnce("STALE_BASE")
    .mockResolvedValueOnce({ ...version, id: "next", path: "copy.txt" });
  const close = vi.fn();
  render(<StorageTextEditor source={{ target, path: version.path, cloud: { space, version } }} close={close} />);
  const field = await screen.findByTestId("test-text");
  fireEvent.change(field, { target: { value: "edit\nline" } });
  fireEvent.keyDown(field, { key: "s", ctrlKey: true, isComposing: true });
  expect(save).not.toHaveBeenCalled();
  fireEvent.keyDown(field, { key: "s", ctrlKey: true });
  await screen.findByRole("alert");
  expect(save).toHaveBeenCalledWith("vault", "index.txt", "\uFEFFedit\r\nline", version, expect.any(String));
  expect(field).toHaveValue("edit\nline");
  fireEvent.click(screen.getByTestId("storage-editor-close"));
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("storage-editor-keep"));
  fireEvent.click(screen.getByTestId("storage-editor-copy"));
  fireEvent.change(screen.getByTestId("storage-editor-path"), { target: { value: "copy.txt" } });
  fireEvent.click(screen.getByTestId("storage-editor-save"));
  await waitFor(() => expect(screen.getByTestId("storage-editor-status")).toHaveTextContent("Version saved"));
  expect(save).toHaveBeenLastCalledWith("vault", "copy.txt", "\uFEFFedit\r\nline", null, expect.any(String));
  fireEvent.click(screen.getByTestId("storage-editor-close"));
  expect(close).toHaveBeenCalledWith(true);
});

it("keeps history read only and never saves over the current version", async () => {
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  vi.spyOn(storage, "readText").mockResolvedValue("history");
  const save = vi.spyOn(storage, "saveText");
  render(<StorageTextEditor source={{ target, path: version.path, cloud: { space, version, history: true } }} close={vi.fn()} />);
  expect(await screen.findByTestId("test-text")).toHaveAttribute("readonly");
  expect(screen.getByTestId("storage-editor-save")).toBeDisabled();
  expect(save).not.toHaveBeenCalled();
});

const health = { heads: ["peer"], conflicts: 0, error: null, pending: 0 };
const peer = { ...version, id: "peer", path: "renamed.txt", parents: [version.id] };

it("adopts a newer Drive head only when the open document is still clean", async () => {
  setLocale("en");
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  vi.spyOn(storage, "list").mockResolvedValue({ heads: [peer], pending: [] });
  vi.spyOn(storage, "readText").mockResolvedValueOnce("before").mockResolvedValueOnce("peer edit");
  const save = vi.spyOn(storage, "saveText").mockResolvedValue({ ...peer, id: "draft", queued: true });
  const source = { target, path: version.path, cloud: { space, version } };
  render(<StorageTextEditor source={source} health={health} close={vi.fn()} />);
  const field = await screen.findByTestId("test-text");
  await waitFor(() => expect(field).toHaveValue("peer edit"));
  expect(screen.getByTestId("storage-editor-path")).toHaveValue("renamed.txt");
  fireEvent.change(field, { target: { value: "new local text" } });
  fireEvent.click(screen.getByTestId("storage-editor-save"));
  await waitFor(() => expect(screen.getByTestId("storage-editor-status")).toHaveTextContent("Waiting to upload"));
  expect(save).toHaveBeenCalledWith(space.id, peer.path, "new local text", peer, expect.any(String));
});

it("a slow peer read cannot erase text entered while Drive was downloading", async () => {
  setLocale("en");
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  vi.spyOn(storage, "list").mockResolvedValue({ heads: [peer], pending: [] });
  let finish!: (s: string) => void;
  const read = vi.spyOn(storage, "readText").mockResolvedValueOnce("before")
    .mockReturnValueOnce(new Promise<string>((resolve) => { finish = resolve; }));
  const source = { target, path: version.path, cloud: { space, version } };
  render(<StorageTextEditor source={source} health={health} close={vi.fn()} />);
  const field = await screen.findByTestId("test-text");
  await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
  fireEvent.change(field, { target: { value: "typing during download" } });
  finish("late remote text");
  await waitFor(() => expect(screen.getByTestId("storage-editor-peer")).toHaveTextContent("Your edits are preserved"));
  expect(field).toHaveValue("typing during download");
  expect(screen.getByTestId("storage-editor-path")).toHaveValue(version.path);
  expect(read).toHaveBeenCalledTimes(2);
});
