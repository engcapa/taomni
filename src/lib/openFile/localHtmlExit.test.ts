import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDocumentStore } from "../../stores/documentStore";
import { localHtmlTransport, type LocalHtmlPreview } from "../ipc/localHtml";
import type { HtmlExitClaim } from "../ipc/localHtmlExit";
import {
  browserOwnsExitDecision, documentOwnsExitDecision, dropBrowserExit, dropOfflineExit, holdBrowserExit,
} from "./exitDecisions";
import {
  abortHtmlPrompt, beginOperation, endOperation, resetOperationStateForTests,
  submitHtmlCloseDecision as decide, useHtmlClosePromptStore as prompt,
} from "./localHtmlClosePrompt";
import { HtmlExitParticipant, prepareOfflineExit, useOfflineExit } from "./localHtmlExit";
import { LocalHtmlOwner } from "./localHtmlOwner";
import { documentPathKey } from "./pathIdentity";

const ipc = vi.hoisted(() => ({
  listen: vi.fn(), answer: vi.fn(), claim: vi.fn(), review: vi.fn(), release: vi.fn(),
  native: false,
}));
vi.mock("../ipc/localHtmlExit", () => ({ localHtmlExitIpc: ipc }));
vi.mock("../runtime", async importOriginal => ({
  ...await importOriginal<typeof import("../runtime")>(), isTauriRuntime: () => ipc.native,
}));

const file: LocalHtmlPreview = {
  path: "/docs/a.html", name: "a.html", source: "local", allowScripts: false, generation: 5,
  readOnlyReason: null, token: "local-a", url: "http://taomni-preview.localhost/local-a/a.html", id: "a",
};
const key = documentPathKey(file.path);
const original = useDocumentStore.getState();
const store = useDocumentStore.getState;
const discard = vi.fn().mockReturnValue(true);
const stop = vi.fn();
let owner: LocalHtmlOwner;
let participant: HtmlExitParticipant;

function claim(round: HtmlExitClaim["round"], operationId = "exit-1"): HtmlExitClaim {
  return { operationId, round, documents: [{ id: "a", generation: 5 }] };
}

beforeEach(async () => {
  vi.clearAllMocks();
  ipc.native = false;
  ipc.listen.mockResolvedValue(stop);
  ipc.answer.mockResolvedValue(undefined);
  ipc.release.mockResolvedValue(undefined);
  useDocumentStore.setState({ ...original, documents: {}, discardIfVersion: discard }, true);
  owner = new LocalHtmlOwner({
    ...localHtmlTransport,
    attach: async () => ({ label: "main", instance: "native-lease" }),
    snapshot: async () => [file], pending: async () => [],
  });
  await owner.synchronize();
  participant = new HtmlExitParticipant(owner, true);
  store().createUntitled(file.path, { content: "offline draft", dirty: true });
});

afterEach(() => {
  participant.dispose();
  dropBrowserExit();
  dropOfflineExit("exit-1");
  useOfflineExit.setState({ held: undefined });
  abortHtmlPrompt();
  resetOperationStateForTests();
  useDocumentStore.setState(original, true);
  localStorage.clear();
});

async function accepted() {
  const response = participant.respond(claim("review"));
  expect(prompt.getState()).toMatchObject({ active: true, intent: "exit" });
  decide("discard");
  await expect(response).resolves.toBe(true);
}

describe("offline HTML exit participation", () => {
  it.each(["review", "check"] as const)("releases an invalidated %s during Vault lock", async round => {
    const review = participant.respond(claim("review"));
    if (round === "check") {
      decide("discard");
      await expect(review).resolves.toBe(true);
      await expect(participant.respond(claim("check"))).resolves.toBe(true);
    }
    owner.suspend();
    expect(prompt.getState().active).toBe(false);
    expect(useOfflineExit.getState().held).toBeUndefined();
    expect(documentOwnsExitDecision(key, 0)).toBe(false);
    await expect(review).resolves.toBe(round === "check");
    await expect(participant.respond(claim("commit"))).resolves.toBe(false);
    expect(discard).not.toHaveBeenCalled();
    expect(beginOperation("close")).toBe(true);
    endOperation();
    expect(store().documents[key]).toMatchObject({ dirty: true, content: "offline draft" });
  });

  it("requires a matching review and check before finalizing only the reviewed revision once", async () => {
    await expect(participant.respond(claim("commit"))).resolves.toBe(false);
    await accepted();
    expect(documentOwnsExitDecision(key, 0)).toBe(true);
    expect(documentOwnsExitDecision(key, 1)).toBe(false);
    expect(browserOwnsExitDecision(key, 0)).toBe(false);
    expect(useOfflineExit.getState().held).toBe("exit-1");
    expect(beginOperation("close")).toBe(false);
    await expect(participant.respond(claim("commit"))).resolves.toBe(false);
    await expect(participant.respond(claim("check", "wrong"))).resolves.toBe(false);
    await expect(participant.respond(claim("check"))).resolves.toBe(true);
    await expect(participant.respond(claim("check"))).resolves.toBe(false);
    expect(discard).not.toHaveBeenCalled();
    await expect(participant.respond(claim("commit"))).resolves.toBe(true);
    await expect(participant.respond(claim("commit"))).resolves.toBe(false);
    expect(discard).toHaveBeenCalledExactlyOnceWith(file.path, 0);
    expect(documentOwnsExitDecision(key, 0)).toBe(false);
    expect(beginOperation("close")).toBe(true);
    endOperation();
  });

  it("never discards on an application veto and can review a later edit", async () => {
    await accepted();
    participant.release("wrong");
    expect(participant.current("exit-1")).toBe(true);
    participant.release("exit-1");
    expect(beginOperation("transfer")).toBe(true);
    endOperation();
    store().edit(file.path, "after veto");
    const next = participant.respond(claim("review", "exit-2"));
    expect(prompt.getState().entries[0]).toMatchObject({ path: file.path, editVersion: 1 });
    participant.release("exit-1");
    expect(prompt.getState().active).toBe(true);
    decide("cancel");
    await expect(next).resolves.toBe(false);
    expect(store().documents[key]).toMatchObject({ content: "after veto", dirty: true });
    expect(discard).not.toHaveBeenCalled();
  });

  it.each(["new-edit", "missing-editor", "new-lease", "saving"] as const)(
    "rejects a late commit after %s", async change => {
      await accepted();
      await expect(participant.respond(claim("check"))).resolves.toBe(true);
      if (change === "new-edit") store().edit(file.path, "replacement");
      if (change === "missing-editor") useDocumentStore.setState({ documents: {} });
      if (change === "new-lease") owner.invalidate();
      if (change === "saving") {
        useDocumentStore.setState({ documents: { [key]: { ...store().documents[key], saving: true } } });
      }
      expect(participant.current("exit-1")).toBe(false);
      await expect(participant.respond(claim("commit"))).resolves.toBe(false);
      expect(discard).not.toHaveBeenCalled();
    },
  );

  it("refuses a missing, duplicated, changed or foreign version and a competing transfer", async () => {
    const valid = claim("review");
    const [version] = valid.documents;
    for (const documents of [[], [version, version], [{ ...version, id: "other" }], [{ ...version, generation: 6 }]]) {
      await expect(participant.respond({ ...valid, documents })).resolves.toBe(false);
    }
    expect(beginOperation("transfer")).toBe(true);
    await expect(participant.respond(valid)).resolves.toBe(false);
    expect(prompt.getState().active).toBe(false);
    endOperation();
    await accepted();
  });

  it("does not duplicate an earlier decision for an editor shared with the transitional owner", async () => {
    holdBrowserExit("exit-1", [{ key, editVersion: 0 }]);
    await expect(participant.respond(claim("review"))).resolves.toBe(true);
    expect(prompt.getState().active).toBe(false);
    await participant.respond(claim("check"));
    await participant.respond(claim("commit"));
    expect(discard).not.toHaveBeenCalled();
    expect(browserOwnsExitDecision(key, 0)).toBe(true);
  });

  it("cancels only its own prompt when a native approval is withdrawn", async () => {
    const close = await participant.listen();
    const [request, abort] = ipc.listen.mock.calls[0];
    ipc.claim.mockResolvedValueOnce(claim("review"));
    request("review");
    await vi.waitFor(() => expect(prompt.getState().active).toBe(true));
    abort("unrelated");
    expect(prompt.getState().active).toBe(true);
    abort("exit-1");
    await vi.waitFor(() => expect(ipc.answer).toHaveBeenCalledWith("native-lease", "review", false));
    expect(prompt.getState().active).toBe(false);
    close();
    expect(stop).toHaveBeenCalledOnce();
    expect(discard).not.toHaveBeenCalled();
  });

  it("rejects a late claim after abort, a fabricated notice and a failed receipt", async () => {
    const close = await participant.listen();
    const [request, abort] = ipc.listen.mock.calls[0];
    ipc.claim.mockRejectedValueOnce(new Error("unknown ticket"));
    request("forged");
    await Promise.resolve();
    expect(ipc.answer).not.toHaveBeenCalled();
    ipc.claim.mockResolvedValueOnce(claim("review"));
    request("late");
    abort("exit-1");
    await vi.waitFor(() => expect(ipc.answer).toHaveBeenCalledWith("native-lease", "late", false));
    expect(prompt.getState().active).toBe(false);
    ipc.claim.mockResolvedValueOnce(claim("review", "exit-2"));
    ipc.answer.mockRejectedValueOnce(new Error("window disappeared"));
    request("current");
    await vi.waitFor(() => expect(prompt.getState().active).toBe(true));
    decide("discard");
    await vi.waitFor(() => expect(ipc.answer).toHaveBeenCalledWith("native-lease", "current", true));
    expect(participant.current("exit-2")).toBe(false);
    expect(discard).not.toHaveBeenCalled();
    close();
  });

  it("registers main before native review even when only detached owners have content", async () => {
    ipc.native = true;
    ipc.review.mockResolvedValueOnce(undefined);
    const approval = await prepareOfflineExit("exit-1");
    expect(approval?.current()).toBe(true);
    expect(ipc.listen.mock.invocationCallOrder[0]).toBeLessThan(ipc.review.mock.invocationCallOrder[0]);
    await approval?.release();
    await approval?.release();
    expect(ipc.release).toHaveBeenCalledExactlyOnceWith("exit-1");
    expect(stop).toHaveBeenCalledOnce();
    expect(approval?.current()).toBe(false);
  });

  it("releases a refused native review without sending any final decision", async () => {
    ipc.native = true;
    ipc.review.mockRejectedValueOnce(new Error("child refused"));
    await expect(prepareOfflineExit("exit-1")).resolves.toBeNull();
    expect(ipc.release).toHaveBeenCalledExactlyOnceWith("exit-1");
    expect(stop).toHaveBeenCalledOnce();
    expect(discard).not.toHaveBeenCalled();
  });
});
