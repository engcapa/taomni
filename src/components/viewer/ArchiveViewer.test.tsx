import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { openFile } from "../../lib/openFile";
import { listArchive, previewArchiveEntry } from "../../lib/openFile/archive";
import { viewerReleaseTemp } from "../../lib/viewer";
import { ArchiveViewer } from "./ArchiveViewer";

vi.mock("../../lib/openFile", async (original) => ({
  ...await original<typeof import("../../lib/openFile")>(), openFile: vi.fn(),
}));
vi.mock("../../lib/openFile/archive", async (original) => ({
  ...await original<typeof import("../../lib/openFile/archive")>(),
  listArchive: vi.fn(), previewArchiveEntry: vi.fn(), archiveExtraction: { status: async () => null },
}));
vi.mock("../../lib/viewer", async original => ({
  ...await original<typeof import("../../lib/viewer")>(), viewerReleaseTemp: vi.fn().mockResolvedValue(undefined),
}));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.mocked(openFile).mockReset();
  vi.mocked(previewArchiveEntry).mockReset();
});

it("previews the selected document member as a read-only temp in its archive's host", async () => {
  setLocale("en");
  const entries = ["notes.rtf", "order.pdf", "nested.zip", "run.exe", "folder.docx"].map((name, index) => ({
    name, index, directory: index === 4, size: 24, crc: 10 + index,
  }));
  vi.mocked(listArchive).mockResolvedValue(entries);
  vi.mocked(previewArchiveEntry).mockResolvedValue({ path: "/tmp/archive/notes.rtf", token: "test" });
  render(<ArchiveViewer viewer={{ path: "/docs/bundle.zip", kind: "archive" }} workspaceId="docs" host="explorer" />);

  const rows = await screen.findAllByTestId("archive-entry");
  expect(within(rows[1]).getByRole("button", { name: "Preview order.pdf" })).toBeEnabled();
  for (const row of rows.slice(2)) expect(within(row).queryByTestId("archive-preview")).toBeNull();
  fireEvent.click(within(rows[0]).getByRole("button", { name: "Preview notes.rtf" }));
  await waitFor(() => expect(openFile).toHaveBeenCalledWith(
    { path: "/tmp/archive/notes.rtf", source: "remote-temp", readOnlyReason: "Read-only archive entry" },
    { context: "archive-preview", mode: "taomni", workspaceId: "docs", host: "explorer" },
  ));
  expect(previewArchiveEntry).toHaveBeenCalledWith("/docs/bundle.zip", entries[0]);
});

const entry = { name: "review/REPORT.HTM", index: 0, directory: false, size: 12, crc: 18 };
const copy = { path: "/controlled/temp/REPORT.HTM", token: "copy" };
const viewer = { path: "/docs/bundle.zip", kind: "archive" as const };

it("hands off only the selected HTML member as a read-only preview", async () => {
  setLocale("en");
  vi.mocked(listArchive).mockResolvedValue([entry]);
  vi.mocked(previewArchiveEntry).mockResolvedValue(copy);
  vi.mocked(openFile).mockResolvedValueOnce("preview:report");
  render(<ArchiveViewer viewer={viewer} host="explorer" />);
  fireEvent.click(await screen.findByRole("button", { name: "Preview review/REPORT.HTM" }));
  await waitFor(() => expect(openFile).toHaveBeenCalledWith(
    { path: copy.path, source: "remote-temp", readOnlyReason: "Read-only archive entry" },
    expect.objectContaining({ context: "archive-preview", mode: "taomni", editor: "html", stillCurrent: expect.any(Function) }),
  ));
  expect(previewArchiveEntry).toHaveBeenCalledWith(viewer.path, entry);
  expect(viewerReleaseTemp).not.toHaveBeenCalled();
});

it("drops a late extracted HTML copy when the archive is no longer active", async () => {
  vi.mocked(listArchive).mockResolvedValue([entry]);
  let finish!: (value: typeof copy) => void;
  vi.mocked(previewArchiveEntry).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  const view = render(<ArchiveViewer viewer={viewer} />);
  const button = await screen.findByTestId("archive-preview");
  fireEvent.click(button);
  expect(button).toBeDisabled();
  view.rerender(<ArchiveViewer viewer={viewer} active={false} />);
  view.rerender(<ArchiveViewer viewer={viewer} active />);
  finish(copy);
  await waitFor(() => expect(viewerReleaseTemp).toHaveBeenCalledWith(copy.path));
  expect(openFile).not.toHaveBeenCalled();
});

it("releases a cancelled HTML request and retries with a fresh temporary copy", async () => {
  vi.mocked(listArchive).mockResolvedValue([entry]);
  vi.mocked(previewArchiveEntry).mockResolvedValueOnce(copy).mockResolvedValueOnce({ ...copy, path: "/temp2/report.htm" });
  vi.mocked(openFile).mockResolvedValueOnce(undefined).mockResolvedValueOnce("preview:retry");
  render(<ArchiveViewer viewer={viewer} />);
  const button = await screen.findByTestId("archive-preview");
  fireEvent.click(button);
  await waitFor(() => expect(viewerReleaseTemp).toHaveBeenCalledWith(copy.path));
  fireEvent.click(button);
  await waitFor(() => expect(openFile).toHaveBeenCalledTimes(2));
  expect(viewerReleaseTemp).toHaveBeenCalledTimes(1);
});
