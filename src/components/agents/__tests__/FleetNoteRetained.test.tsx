import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { applyOwnerNote, reviewNewNote } from "../../../lib/orchestration/noteOwner";
import {
  applyVersion, dismissVersion, noteVersions, openVersion, previewRetained, previewVersion, type VersionPage, type VersionView,
} from "../../../lib/orchestration/noteVersion";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { enterNotesEditor } from "../../../stores/notesEditorOwnership";
import { NOTE_TAGS_STORAGE_KEY, NOTES_STORAGE_KEY, invokeNotes, loadNotes } from "../../../stubs/commands/notes";
import { noteOwnerFixture } from "../../../stubs/commands/orchestrationNoteOwner";
import { FleetNoteVersions } from "../FleetNoteVersions";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const initial = window.location.href;
const locale = getLocale();
const owner = { generation: "g", subscriptionId: "sub" };
const target = { ...owner, timeline: true, multiple: true, retained: true };
const path = "/?fleetFixture=note-owner&versions=1&versionHistory=1&versionRedo=1&versionRetained=1";
const grants = ["notes.ownerVersion", "notes.ownerWrite", "notes.ownerHistory", "notes.ownerRedo", "notes.ownerRetained"];
const original = "Original public text";
const first = "公开更新第一版";
const second = "Final public revision";
const version = (key: string) => screen.getByTestId("fleet-note-version-" + key);
const find = (key: string) => screen.findByTestId("fleet-note-version-" + key);
const retained = (key: string) => screen.getByTestId("fleet-note-retained-" + key);
const click = (key: string) => fireEvent.click(version(key));
const operations = (type: string) => invoke.mock.calls.map(([, args]) => args.request?.owner?.version)
  .filter((v) => v?.type === type);
let state = { generation: "g" };
const respond = (cmd: string, args: Record<string, unknown>) => cmd === "notes_get"
  ? invokeNotes(cmd, args) : noteOwnerFixture(args, state);

beforeEach(async () => {
  window.history.replaceState({}, "", path);
  setLocale("en");
  state = { generation: "g" };
  fleet.setState({ ...fleet.getInitialState(), connected: true, loading: false,
    windowLabel: "main", ...owner, capabilities: grants }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked", requiresUnlock: false }, true);
  for (const key of [NOTES_STORAGE_KEY, NOTE_TAGS_STORAGE_KEY]) localStorage.removeItem(key);
  invoke.mockReset().mockImplementation(respond);
  await applyOwnerNote(owner, await reviewNewNote(owner, { title: "Public summary", body: original }));
  for (const body of [first, second]) {
    await applyVersion(target, await previewVersion(target, await source(), body), true);
  }
  invoke.mockClear();
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", initial);
  setLocale(locale);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  for (const key of [NOTES_STORAGE_KEY, NOTE_TAGS_STORAGE_KEY]) localStorage.removeItem(key);
});

async function current() {
  const rows = (await noteVersions(target)).items.filter((r) => r.state === "reviewable");
  expect(rows).toHaveLength(1);
  return rows[0];
}

async function source() {
  return openVersion(target, await current(), "update");
}

async function edit() {
  render(<FleetNoteVersions />);
  fireEvent.click(screen.getByTestId("fleet-note-timeline-open"));
  click("history");
  const list = await find("choice") as HTMLSelectElement;
  fireEvent.change(list, { target: { value: list.options[1].value } });
  click("read");
  click("edit");
  await waitFor(() => expect(version("body")).toHaveFocus());
}

function alterPage(change: (page: VersionPage) => void) {
  invoke.mockImplementationOnce(async (cmd, args) => {
    const page = await respond(cmd, args) as VersionPage;
    change(page);
    return page;
  });
}

async function selectHead() {
  render(<FleetNoteVersions />);
  fireEvent.click(screen.getByTestId("fleet-note-timeline-open"));
  await act(async () => { click("history"); });
  const list = version("choice") as HTMLSelectElement;
  fireEvent.change(list, { target: { value: list.options[1].value } });
  click("read");
}

it.each(["undo", "redo"] as const)("R2206 rejects a visible %s copy linked to a different note before showing text", async (side) => {
  if (side === "redo") await applyVersion(target, await openVersion(target, await current(), "undo"), true);
  invoke.mockClear();
  alterPage((page) => {
    const prior = page.items.find((r) => r.kind === "update" && r.state === "unverified"
      && r.versionId.endsWith(side === "undo" ? "01" : "02"))!;
    prior.createdBy = crypto.randomUUID();
  });
  await selectHead();
  const action = () => side === "undo" ? version("undo") : screen.getByTestId("fleet-note-timeline-redo");
  await act(async () => { fireEvent.click(action()); });
  expect(screen.queryByTestId("fleet-note-version-original")).toBeNull();
  expect(screen.queryByTestId("fleet-note-version-proposed")).toBeNull();
  expect(version("error")).toHaveTextContent("Review unavailable");
  expect(operations("dismiss")).toHaveLength(1);
  expect(operations("commit")).toHaveLength(0);
  expect(loadNotes()[0].body).toBe(side === "undo" ? second : first);
  await act(async () => { click("history"); });
  expect(version("choice")).toHaveValue("");
  expect(action()).toBeDisabled();
});

it.each(["time", "archive"])("R2206 rejects a retained %s contradiction even with valid copy counts and bytes", async (fault) => {
  alterPage((page) => {
    const earlier = page.items.find((r) => r.kind === "update" && r.state === "unverified")!;
    if (fault === "archive") earlier.kind = "archive";
    else {
      earlier.authorizedAtMs--;
      page.items.sort((a, b) => b.authorizedAtMs - a.authorizedAtMs);
    }
  });
  await selectHead();
  await act(async () => { click("edit"); });
  expect(screen.queryByTestId("fleet-note-version-body")).toBeNull();
  expect(screen.queryByTestId("fleet-note-retained-info")).toBeNull();
  expect(operations("dismiss")).toHaveLength(1);
  expect(operations("previewRetained")).toHaveLength(0);
  expect(document.body).not.toHaveTextContent(second);
});

it.each(["two heads", "wrong creator"])("R2206 refuses a contradictory history page with %s", async (fault) => {
  alterPage((page) => {
    const root = page.items.find((r) => r.kind === "create")!;
    if (fault === "two heads") root.state = "reviewable";
    else {
      root.createdBy = crypto.randomUUID();
      root.kind = "update";
    }
  });
  await expect(noteVersions(target)).rejects.toThrow();
  expect(operations("read")).toHaveLength(0);
});

it("R2206 binds the listed row to its original subscription and refuses a detached clone before read", async () => {
  const head = await current();
  await expect(openVersion({ ...target, subscriptionId: "other" }, head, "update")).rejects.toThrow();
  await expect(openVersion(target, { ...head }, "update")).rejects.toThrow();
  expect(operations("read")).toHaveLength(0);
});

it("R2206 refuses a new operation ID already listed for another decision", async () => {
  alterPage((page) => {
    const prior = page.items.at(-1)!;
    const versionId = "76b36eb0-7081-4e5b-9384-000000000003";
    page.items.push({ ...prior, kind: "create", createdBy: versionId, versionId, state: "retired" });
  });
  await selectHead();
  await act(async () => { click("edit"); });
  expect(screen.queryByTestId("fleet-note-version-original")).toBeNull();
  expect(operations("dismiss")).toHaveLength(1);
  expect(operations("commit")).toHaveLength(0);
});

it("R2206 allows genuine copies on unrequested pages without reading another title or auto-paging", async () => {
  alterPage((page) => {
    const head = page.items.find((r) => r.state === "reviewable")!;
    const unrelated = Array.from({ length: 9 }, () => {
      const versionId = crypto.randomUUID();
      return { ...head, versionId, createdBy: versionId, kind: "create" as const, state: "retired" as const, undoDepth: 0 };
    });
    page.items = [head, ...unrelated];
    page.more = true;
  });
  await selectHead();
  await act(async () => { click("edit"); });
  expect(version("body")).toHaveValue(second);
  await act(async () => { fireEvent.click(retained("undo-1")); });
  expect(version("proposed")).toHaveTextContent(original);
  expect(operations("history")).toHaveLength(1);
  expect(operations("read")).toHaveLength(1);
  expect(operations("commit")).toHaveLength(0);
});

it.each(["capability", "vault", "subscription", "generation", "disconnect", "hidden"])(
  "R2206 retires the old approval even if %s is restored in the same event", async (fault) => {
    await selectHead();
    await act(async () => { click("edit"); });
    await act(async () => { fireEvent.click(retained("undo-1")); });
    for (const box of [version("public"), version("backup"), screen.getByTestId("fleet-note-timeline-consent")]) {
      fireEvent.click(box);
    }
    const confirm = version("apply");
    expect(confirm).toBeEnabled();
    const visibility = vi.spyOn(document, "hidden", "get");
    try {
      await act(async () => {
        if (fault === "capability") fleet.setState({ capabilities: grants.slice(0, -1) });
        if (fault === "vault") vault.setState({ transitionPending: true });
        if (fault === "subscription") fleet.setState({ subscriptionId: "elsewhere" });
        if (fault === "generation") fleet.setState({ generation: "new" });
        if (fault === "disconnect") fleet.setState({ connected: false });
        if (fault === "hidden") {
          visibility.mockReturnValue(true);
          document.dispatchEvent(new Event("visibilitychange"));
          visibility.mockReturnValue(false);
          document.dispatchEvent(new Event("visibilitychange"));
        }
        fleet.setState({ ...owner, connected: true, capabilities: grants });
        vault.setState({ transitionPending: false });
        fireEvent.click(confirm);
      });
    } finally { visibility.mockRestore(); }
    expect(operations("commit")).toHaveLength(0);
    expect(operations("dismiss")).toHaveLength(1);
    expect(screen.queryByTestId("fleet-note-version-modal")).toBeNull();
    expect(loadNotes()[0].body).toBe(second);
    fireEvent.click(screen.getByTestId("fleet-note-timeline-open"));
    expect(screen.queryByTestId("fleet-note-version-original")).toBeNull();
    expect(screen.queryByTestId("fleet-note-version-proposed")).toBeNull();
    await act(async () => { click("history"); });
    expect(version("choice")).toHaveValue("");
    expect(version("edit")).toBeDisabled();
  },
);

it("R2206 withdraws a late read without repopulating a reopened timeline", async () => {
  await selectHead();
  let release!: () => void;
  const hold = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await respond(cmd, args);
    await hold;
    return result;
  });
  click("edit");
  act(() => {
    fleet.setState({ subscriptionId: "elsewhere" });
    fleet.setState(owner);
  });
  expect(screen.queryByTestId("fleet-note-version-modal")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-note-timeline-open"));
  await act(async () => { release(); });
  expect(operations("dismiss")).toHaveLength(1);
  expect(version("history")).toBeEnabled();
  expect(document.body).not.toHaveTextContent(second);
  expect(screen.queryByTestId("fleet-note-version-choice")).toBeNull();
  expect(operations("commit")).toHaveLength(0);
});

function approve() {
  for (const box of [version("public"), version("backup"), screen.getByTestId("fleet-note-timeline-consent")]) {
    expect(box).not.toBeChecked();
    expect(version("apply")).toBeDisabled();
    fireEvent.click(box);
  }
  expect(version("apply")).toBeEnabled();
  click("apply");
}

it("does not overwrite a draft or send its contents and binds the chosen original to a new update", async () => {
  await edit();
  expect(retained("info")).toHaveTextContent("one retained copy");
  fireEvent.change(version("body"), { target: { value: "Unsaved" } });
  expect(retained("undo-1")).toBeDisabled();
  expect(retained("info")).toHaveTextContent("edits are still");
  fireEvent.click(retained("undo-1"));
  expect(operations("previewRetained")).toHaveLength(0);
  expect(version("body")).toHaveValue("Unsaved");
  fireEvent.change(version("body"), { target: { value: second } });
  fireEvent.click(retained("undo-1"));
  expect(await find("proposed")).toHaveTextContent(original);
  expect(version("close")).toHaveFocus();
  expect(version("original")).toHaveTextContent(second);
  expect(retained("selected")).toHaveTextContent("Earlier copy 2");
  expect(loadNotes()[0].body).toBe(second);
  const [request] = operations("previewRetained");
  expect(request).toMatchObject({ selected: { side: "undo", index: 1 }, confirmed: true });
  expect(request).not.toHaveProperty("body");
  expect(request).not.toHaveProperty("noteId");
  approve();
  expect(await find("receipt")).toHaveTextContent("Undo copies · 3");
  expect(retained("receipt")).toHaveTextContent(request.selected.entry.versionId);
  expect(operations("commit")).toHaveLength(1);
  expect(operations("commit")[0].selected).toEqual(request.selected);
  expect(loadNotes()[0].body).toBe(original);
  const undo = await openVersion(target, await current(), "undo");
  expect(undo.after).toBe(second);
});

it("keeps both later copies through three cancellations before recording only the chosen update", async () => {
  for (let i = 0; i < 2; i++) {
    await applyVersion(target, await openVersion(target, await current(), "undo"), true);
  }
  invoke.mockClear();
  const head = await current();
  const draft = await source();
  await dismissVersion(target, draft.review, draft);
  for (const [index, expected] of [first, second].entries()) {
    const preview = await previewRetained(target, await source(), "redo", index);
    expect(preview.after).toBe(expected);
    expect(preview.before).toBe(original);
    await dismissVersion(target, preview.review, preview);
    expect(await current()).toEqual(head);
    expect(loadNotes()[0].body).toBe(original);
  }
  expect(operations("commit")).toHaveLength(0);
  const chosen = await previewRetained(target, await source(), "redo", 1);
  expect(chosen.selected?.entry.versionId).toBe("76b36eb0-7081-4e5b-9384-000000000002");
  const receipt = await applyVersion(target, chosen, true);
  expect(receipt.operationId).toBe("76b36eb0-7081-4e5b-9384-000000000008");
  expect(operations("commit")).toHaveLength(1);
  expect(await current()).toMatchObject({ undoDepth: 1, redoDepth: 0 });
  expect(loadNotes()[0].body).toBe(second);
});

it("previews the farther redo, discloses both removals and cancels without advancing", async () => {
  for (let i = 0; i < 2; i++) {
    await applyVersion(target, await openVersion(target, await current(), "undo"), true);
  }
  invoke.mockClear();
  await edit();
  expect(version("body")).toHaveValue(original);
  expect(retained("redo-0")).toBeEnabled();
  fireEvent.click(retained("redo-1"));
  expect(await find("proposed")).toHaveTextContent(second);
  expect(retained("selected")).toHaveTextContent("Later copy 2");
  expect(screen.getByTestId("fleet-note-timeline-evicted")).toHaveTextContent("all 2 later copies");
  click("back");
  await waitFor(() => expect(operations("dismiss")).toHaveLength(1));
  expect(operations("commit")).toHaveLength(0);
  expect(loadNotes()[0].body).toBe(original);
  expect(await current()).toMatchObject({ undoDepth: 0, redoDepth: 2 });
});

it.each(["grant", "subscription", "vault", "editor"])("drops a retained review after %s changes", async (reason) => {
  await edit();
  fireEvent.click(retained("undo-0"));
  expect(await find("proposed")).toHaveTextContent(first);
  act(() => {
    if (reason === "grant") fleet.setState({ capabilities: grants.slice(0, -1) });
    if (reason === "subscription") fleet.setState({ subscriptionId: "replaced" });
    if (reason === "vault") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    if (reason === "editor") enterNotesEditor()?.();
  });
  await waitFor(() => expect(screen.queryByTestId("fleet-note-version-proposed")).toBeNull());
  expect(operations("commit")).toHaveLength(0);
  expect(loadNotes()[0].body).toBe(second);
});

it("keeps the old timeline available when the new capability is absent", async () => {
  fleet.setState({ capabilities: grants.slice(0, -1) });
  await edit();
  expect(screen.queryByTestId("fleet-note-retained-undo-0")).toBeNull();
  expect(version("body")).toHaveValue(second);
});

it("rejects wrong directions, out-of-range or cloned reviews and consumes the exact object once", async () => {
  const view = await source();
  const count = invoke.mock.calls.length;
  await expect(previewRetained({ ...target, retained: false }, view, "undo", 0)).rejects.toThrow();
  for (const index of [-1, 0.5, 2, 4, Infinity]) {
    await expect(previewRetained(target, view, "undo", index)).rejects.toThrow();
  }
  await expect(previewRetained(target, view, "redo", 0)).rejects.toThrow();
  await expect(previewRetained(target, structuredClone(view), "undo", 0)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  const preview = await previewRetained(target, view, "undo", 0);
  expect(Object.isFrozen(preview.selected)).toBe(true);
  expect(Object.isFrozen(preview.selected?.entry)).toBe(true);
  expect(preview.selected?.entry.bytes).toBe(new TextEncoder().encode(first).length);
  await expect(previewRetained(target, view, "undo", 0)).rejects.toThrow();
  await expect(applyVersion(target, structuredClone(preview), true)).rejects.toThrow();
  const receipt = await applyVersion(target, preview, true);
  expect(receipt.selected).toEqual(preview.selected);
  await expect(applyVersion(target, preview, true)).rejects.toThrow();
  expect(operations("commit")).toHaveLength(1);
});

it.each(["id", "position", "side", "width", "time", "shape", "text"])("does not render a substituted %s", async (fault) => {
  const view = await source();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const forged = await respond(cmd, args) as VersionView;
    const selected = forged.selected!;
    if (fault === "id") selected.entry.versionId = view.versionId;
    if (fault === "position") selected.index = 1;
    if (fault === "side") selected.side = "redo";
    if (fault === "width") selected.entry.bytes += 1;
    if (fault === "time") selected.entry.authorizedAtMs -= 1;
    if (fault === "shape") Object.assign(selected, { body: "injected" });
    if (fault === "text") forged.after = "replacement";
    return forged;
  });
  await expect(previewRetained(target, view, "undo", 0)).rejects.toThrow();
  expect(loadNotes()[0].body).toBe(second);
  expect(operations("commit")).toHaveLength(0);
});

it("treats a mismatched final decision as unknown without retrying an applied write", async () => {
  const view = await previewRetained(target, await source(), "undo", 1);
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await respond(cmd, args) as Record<string, unknown>;
    return { ...result, selected: { ...view.selected, index: 0 } };
  });
  await expect(applyVersion(target, view, true)).rejects.toThrow();
  await expect(applyVersion(target, view, true)).rejects.toThrow();
  expect(loadNotes()[0].body).toBe(original);
  expect(operations("commit")).toHaveLength(1);
});
