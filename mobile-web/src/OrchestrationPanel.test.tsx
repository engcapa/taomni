import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { OrchestrationPanel } from "./OrchestrationPanel";
import { loadDrafts, recordDraftReplyAuthority } from "./orchDrafts";
import type { Instance } from "./api";

const instance: Instance = {
  id: "inst-1",
  endpoint: "http://127.0.0.1:8787",
  label: "Dev Host",
  token: "tok-123",
  deviceId: "dev-1",
};

beforeEach(() => {
  window.localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Mobile OrchestrationPanel (TASK-19 / R3-05 / R3-13)", () => {
  it("preserves question drafts across offline/reload, uses authorizedWorkspaceRoots, and sends generation+target bindings", async () => {
    const payload = JSON.stringify({
      snapshot: {
        generation: "g1",
        watermarkSeq: "3",
        runs: [{ id: "run-1", projectId: "billing", objective: "Fix", state: "active" }],
        tasks: [],
        approvals: [
          {
            id: "appr-1",
            taskId: "t-1",
            revision: "1",
            ownerLabel: "main",
            previewHash: "h1",
            state: "open",
            personOnly: true,
            targetId: "cb.ts",
            preview: { target: "display-only-hint", summary: "edit" },
          },
        ],
        questions: [
          { id: "q-1", dispatchId: "d-1", revision: "1", body: "Use 24h?", status: "open" },
        ],
      },
      deviceCapabilities: { observe: true, reply: true, approve: true, operate: true },
      replyAuthorityEpoch: "0",
      authorizedWorkspaceRoots: ["/srv/profile/mobile-workspaces", "/srv/profile/extra-root"],
    });
    let requested = false;
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (url) => {
      const targetDir = "/srv/profile/extra-root/billing";
      if (String(url).endsWith("/orchestration/workspace")) {
        requested = true;
        return new Response(JSON.stringify({ action: "handover", id: "offer", target: "desktop", runId: "run-1", targetDir }));
      }
      const data = JSON.parse(payload);
      if (requested) data.snapshot.runs[0].mobileHandover = {
        id: "offer", direction: "desktop", state: "pending", targetDir, expires: Date.now() + 300000,
      };
      return new Response(JSON.stringify(data), { status: 200, headers: { "Content-Type": "application/json" } });
    });

    const { rerender, unmount } = render(<OrchestrationPanel instance={instance} online={false} />);
    await screen.findByTestId("mobile-orch-approval-appr-1");

    // Offline approvals are disabled. Draft storage must not expose plaintext.
    expect(screen.getByTestId("mobile-orch-allow-appr-1")).toBeDisabled();
    expect(screen.getByTestId("mobile-orch-offline-guard")).toBeInTheDocument();
    fireEvent.change(screen.getByTestId("mobile-orch-draft-q-1"), { target: { value: "Keep 24h" } });
    expect(screen.getByTestId("mobile-orch-answer-q-1")).toBeDisabled();

    expect(JSON.stringify(window.localStorage)).not.toContain("Keep 24h");
    // Unmount and remount online -> offline draft recovered, approval NOT auto-sent!
    unmount();
    render(<OrchestrationPanel instance={instance} online={true} />);
    await screen.findByTestId("mobile-orch-draft-q-1");
    expect(screen.getByTestId("mobile-orch-draft-q-1")).toHaveValue("Keep 24h");
    expect(screen.getByTestId("mobile-orch-allow-appr-1")).toBeEnabled();

    // Workspace selector populates real authorizedWorkspaceRoots (NEVER hardcoded /workspace)!
    const rootSelect = screen.getByTestId("mobile-orch-workspace-select");
    expect(rootSelect).toHaveValue("/srv/profile/mobile-workspaces");
    fireEvent.change(rootSelect, { target: { value: "/srv/profile/extra-root" } });
    expect(screen.getByTestId("mobile-orch-handover-run-1")).toBeDisabled();
    fireEvent.change(screen.getByTestId("mobile-orch-folder"), { target: { value: "../outside" } });
    expect(screen.getByTestId("mobile-orch-handover-run-1")).toBeDisabled();
    fireEvent.change(screen.getByTestId("mobile-orch-folder"), { target: { value: "billing" } });
    fireEvent.click(screen.getByTestId("mobile-orch-handover-run-1"));
    await waitFor(() => expect(screen.getByTestId("mobile-orch-status")).toHaveTextContent("/srv/profile/extra-root"));
    const handoverReq = fetchMock.mock.calls.find(([url]) => String(url).endsWith("/orchestration/workspace"));
    expect(JSON.parse(String(handoverReq?.[1]?.body))).toEqual({
      action: "handover",
      targetDir: "/srv/profile/extra-root/billing",
      expectedGeneration: "g1",
      runId: "run-1",
    });

    // Approval sends expectedGeneration & expectedTargetId bindings!
    fireEvent.click(screen.getByTestId("mobile-orch-allow-appr-1"));
    await waitFor(() => {
      const approveReq = fetchMock.mock.calls.find(([url]) => String(url).endsWith("/orchestration/approve"));
      expect(approveReq).toBeDefined();
      expect(JSON.parse(String(approveReq?.[1]?.body))).toEqual(
        expect.objectContaining({
          approvalId: "appr-1",
          expectedGeneration: "g1",
          expectedTargetId: "cb.ts",
          cachedOffline: false,
        }),
      );
    });
    void rerender;
  });
});

it("requires review when the question changes and isolates drafts by device", async () => {
  let revision = "1";
  const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(JSON.stringify({
    snapshot: { generation: "g1", runs: [], approvals: [], tasks: [],
      questions: [{ id: "q2", dispatchId: "d", revision, status: "open", body: "Confirm?" }] },
    deviceCapabilities: { observe: true, reply: true },
    replyAuthorityEpoch: "0",
  })));
  const view = render(<OrchestrationPanel instance={instance} online={false} />);
  fireEvent.change(await screen.findByLabelText("答复草稿"), { target: { value: "offline" } });
  revision = "2";
  view.rerender(<OrchestrationPanel instance={instance} online />);
  await screen.findByText("沿用草稿");
  expect(screen.getByText("发送答复")).toBeDisabled();
  expect(fetchMock.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
  fireEvent.click(screen.getByText("沿用草稿"));
  expect(screen.getByText("发送答复")).toBeEnabled();
  view.rerender(<OrchestrationPanel instance={{ ...instance, deviceId: "other" }} online />);
  expect(await screen.findByLabelText("答复草稿")).toHaveValue("");
});

it("binds mobile commits to the inspected git HEAD, authorized folder, generation and literal file list", async () => {
  const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (url, init) => {
    if (String(url).endsWith("/snapshot")) return new Response(JSON.stringify({
      snapshot: { generation: "g2", runs: [], tasks: [], approvals: [], questions: [] },
      deviceCapabilities: { observe: true, operate: true },
      authorizedWorkspaceRoots: ["/authorized"],
    }));
    const { action, operationId } = JSON.parse(String(init?.body));
    return new Response(JSON.stringify(action === "commit" ? { action: "commitJob", operationId, status: "succeeded", result: { headOid: "def", committedFiles: ["a.txt"] } } : { action, targetDir: "/authorized/repo", headOid: "abc", branchRef: "refs/heads/main", worktreeId: "1".repeat(64) }));
  });
  render(<OrchestrationPanel instance={instance} online />);
  fireEvent.change(await screen.findByTestId("mobile-orch-folder"), { target: { value: "repo" } });
  fireEvent.click(screen.getByText(/管理工作区/));
  fireEvent.click(screen.getByText("读取提交基线"));
  await screen.findByText("HEAD · abc");
  for (const [label, value] of [["作者", "Dev"], ["邮箱", "dev@example.invalid"], ["提交说明", "Fix"],
    ["相对路径，每行一个文件", "a.txt"]]) {
    fireEvent.change(screen.getByLabelText(label), { target: { value } });
  }
  fireEvent.click(screen.getByText("仅提交以上文件"));
  await screen.findByText(/已提交 def/);
  expect(JSON.parse(String(fetchMock.mock.calls.at(-1)?.[1]?.body))).toEqual({
    action: "commit", targetDir: "/authorized/repo", files: ["a.txt"], authorName: "Dev",
    authorEmail: "dev@example.invalid", expectedGeneration: "g2", expectedHeadOid: "abc", expectedBranchRef: "refs/heads/main", expectedWorktreeId: "1".repeat(64), commitMessage: "Fix", operationId: expect.any(String),
  });
  expect(screen.queryByText("仅提交以上文件")).toBeNull();
});

it("shows the desktop response after reconnecting without replaying the request", async () => {
  let state = "pending";
  const get = vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(JSON.stringify({
    snapshot: { generation: "one", watermarkSeq: "1", tasks: [], approvals: [], questions: [],
      runs: [{ id: "r", objective: "Review", projectId: "demo", state: "active",
        mobileHandover: { state, targetDir: "/project/demo" } }] },
    deviceCapabilities: { observe: true, operate: true }, authorizedWorkspaceRoots: ["/project"],
  })));
  const view = render(<OrchestrationPanel instance={instance} online />);
  expect(await screen.findByTestId("mobile-orch-handover-status")).toHaveTextContent("等待桌面确认");
  expect(screen.getByTestId("mobile-orch-handover-r")).toBeDisabled();
  view.rerender(<OrchestrationPanel instance={instance} online={false} />);
  state = "accepted";
  view.rerender(<OrchestrationPanel instance={instance} online />);
  await waitFor(() => expect(screen.getByTestId("mobile-orch-handover-status")).toHaveTextContent("桌面已接收"));
  expect(get.mock.calls.every(([url]) => String(url).endsWith("/orchestration/snapshot"))).toBe(true);
});

it("accepts only the pending phone offer after online synchronization and verifies the exact receipt", async () => {
  const snapshot = () => ({
    snapshot: { generation: "g2", watermarkSeq: "3", tasks: [], approvals: [], questions: [],
      runs: [{ id: "r2", objective: "Review", projectId: "demo", state: "active",
        mobileHandover: { id: "offer-2", state, targetDir: "/project/demo", direction: "mobile" } }] },
    deviceCapabilities: { observe: true, operate: true }, authorizedWorkspaceRoots: ["/project"],
  });
  let state = "pending";
  const calls = vi.spyOn(globalThis, "fetch").mockImplementation(async (url, init) => {
    if (String(url).endsWith("/snapshot")) return new Response(JSON.stringify(snapshot()));
    expect(JSON.parse(String(init?.body))).toEqual({
      action: "handover_accept", handoverId: "offer-2", runId: "r2", targetDir: "/project/demo",
      expectedGeneration: "g2",
    });
    state = "accepted";
    return new Response(JSON.stringify({ id: "offer-2", runId: "r2", state, direction: "mobile" }));
  });
  const view = render(<OrchestrationPanel instance={instance} online={false} />);
  expect(await screen.findByTestId("mobile-orch-handover-accept")).toBeDisabled();
  view.rerender(<OrchestrationPanel instance={instance} online />);
  await waitFor(() => expect(screen.getByTestId("mobile-orch-handover-accept")).toBeEnabled());
  expect(calls.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
  fireEvent.click(screen.getByTestId("mobile-orch-handover-accept"));
  await waitFor(() => expect(screen.getByTestId("mobile-orch-handover-status")).toHaveTextContent("手机已接收"));
  expect(calls.mock.calls.filter(([url]) => String(url).endsWith("/workspace"))).toHaveLength(1);
  expect(screen.queryByTestId("mobile-orch-handover-accept")).toBeNull();
});

it("fails closed without the canonical approval target and clears a revoked view on reconnect", async () => {
  const snapshot = {
    snapshot: {
      generation: "g1", watermarkSeq: "2",
      runs: [], tasks: [], questions: [],
      approvals: [{ id: "legacy", taskId: "t1", revision: "1", ownerLabel: "main",
        previewHash: "h1", state: "open", personOnly: false, preview: { target: "only a hint" } }],
    },
    deviceCapabilities: { observe: true, reply: true, approve: true, operate: false },
    replyAuthorityEpoch: "0",
  };
  let revoked = false;
  const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async () =>
    revoked
      ? new Response(JSON.stringify({ error: "unauthorized" }), { status: 401 })
      : new Response(JSON.stringify(snapshot)),
  );
  const view = render(<OrchestrationPanel instance={instance} online />);
  expect(await screen.findByTestId("mobile-orch-approval-legacy")).toBeInTheDocument();
  expect(screen.getByTestId("mobile-orch-allow-legacy")).toBeDisabled();
  view.rerender(<OrchestrationPanel instance={instance} online={false} />);
  revoked = true;
  view.rerender(<OrchestrationPanel instance={instance} online />);
  await waitFor(() => expect(screen.queryByTestId("mobile-orch-approval-legacy")).toBeNull());
  expect(fetchMock.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
});

it("recovers only local reply drafts on a cold offline start and requires a fresh target on reconnect", async () => {
  const paired = { ...instance, id: "cold-offline" };
  let disconnected = false;
  let revision = "1";
  const question = { id: "q-cold", dispatchId: "dispatch-cold", status: "open", body: "Private remote question", revision };
  const calls = vi.spyOn(globalThis, "fetch").mockImplementation(async () => {
    if (disconnected) throw new TypeError("offline");
    return new Response(JSON.stringify({
      snapshot: { generation: "g1", watermarkSeq: "3", runs: [], tasks: [],
        approvals: [{ id: "approval-cold", state: "open", targetId: "private target" }],
        questions: [{ ...question, revision }] },
      deviceCapabilities: { observe: true, reply: true, approve: true, operate: false },
      replyAuthorityEpoch: "0",
    }));
  });
  const first = render(<OrchestrationPanel instance={paired} online />);
  fireEvent.change(await screen.findByTestId("mobile-orch-draft-q-cold"), { target: { value: "Unsent draft" } });
  first.unmount();
  disconnected = true;
  const cold = render(<OrchestrationPanel instance={paired} online={false} />);
  const field = await screen.findByTestId("mobile-orch-local-draft-q-cold");
  expect(field).toHaveValue("Unsent draft");
  expect(screen.queryByText(question.body)).toBeNull();
  expect(screen.queryByTestId("mobile-orch-allow-approval-cold")).toBeNull();
  expect(screen.queryByText("发送答复")).toBeNull();
  fireEvent.change(field, { target: { value: "Edited offline" } });
  disconnected = false;
  revision = "2";
  cold.rerender(<OrchestrationPanel instance={paired} online />);
  await screen.findByText("沿用草稿");
  expect(screen.getByTestId("mobile-orch-draft-q-cold")).toHaveValue("Edited offline");
  expect(screen.getByTestId("mobile-orch-answer-q-cold")).toBeDisabled();
  expect(calls.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
  fireEvent.click(screen.getByText("沿用草稿"));
  expect(screen.getByTestId("mobile-orch-answer-q-cold")).toBeEnabled();
});

it("does not recover cached replies after confirmed device or reply-capability revocation", async () => {
  const paired = { ...instance, id: "revoked-offline" };
  let reply = true;
  let disconnected = false;
  const calls = vi.spyOn(globalThis, "fetch").mockImplementation(async () => {
    if (disconnected) throw new TypeError("offline");
    return new Response(JSON.stringify({
      snapshot: { generation: "g1", watermarkSeq: "3", runs: [], tasks: [], approvals: [],
        questions: [{ id: "q-revoked", dispatchId: "d", revision: "1", status: "open", body: "Question" }] },
      deviceCapabilities: { observe: true, reply, approve: false, operate: false },
      replyAuthorityEpoch: reply ? "0" : "1",
    }));
  });
  const first = render(<OrchestrationPanel instance={paired} online />);
  fireEvent.change(await screen.findByTestId("mobile-orch-draft-q-revoked"), { target: { value: "Do not retain" } });
  reply = false;
  fireEvent.click(screen.getByTestId("mobile-orch-refresh"));
  await waitFor(() => expect(screen.getByTestId("mobile-orch-draft-q-revoked")).toHaveValue(""));
  expect(screen.getByTestId("mobile-orch-draft-q-revoked")).toBeDisabled();
  first.unmount();
  disconnected = true;
  render(<OrchestrationPanel instance={paired} online={false} />);
  await screen.findByTestId("mobile-orch-error");
  expect(screen.queryByTestId("mobile-orch-local-draft-q-revoked")).toBeNull();
  expect(calls.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
});

it("old UI callbacks cannot write or send an old draft after another tab loses and regains reply authority", async () => {
  const paired = { ...instance, deviceId: "cross-tab-regrant" };
  const snapshot = {
    snapshot: { generation: "g", watermarkSeq: "1", runs: [], tasks: [], approvals: [],
      questions: [{ id: "q", dispatchId: "d", revision: "1", body: "Question", status: "open" }] },
    deviceCapabilities: { observe: true, reply: true, approve: false, operate: false },
    deviceAuthorityRevision: "0", replyAuthorityEpoch: "0",
  };
  const calls = vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(JSON.stringify(snapshot)));
  render(<OrchestrationPanel instance={paired} online />);
  const field = await screen.findByTestId("mobile-orch-draft-q");
  fireEvent.change(field, { target: { value: "Old draft" } });
  expect(screen.getByTestId("mobile-orch-answer-q")).toBeEnabled();
  // Simulate the shared storage fence becoming durable before the asynchronous
  // cross-tab storage notification is delivered to this already-rendered view.
  recordDraftReplyAuthority(paired, "1", false);
  recordDraftReplyAuthority(paired, "2", true);
  fireEvent.change(field, { target: { value: "Late old-view edit" } });
  fireEvent.click(screen.getByTestId("mobile-orch-answer-q"));
  expect(await loadDrafts(paired)).toEqual({});
  expect(calls.mock.calls.every(([url]) => String(url).endsWith("/snapshot"))).toBe(true);
  // The HTTP response is now stale relative to the newer persisted epoch.
  fireEvent.click(screen.getByTestId("mobile-orch-refresh"));
  expect(await screen.findByTestId("mobile-orch-error")).toHaveTextContent("设备授权已变化");
  expect(screen.queryByTestId("mobile-orch-draft-q")).toBeNull();
});

it("sends the authenticated snapshot reply epoch with every explicit answer", async () => {
  const paired = { ...instance, deviceId: "answer-epoch" };
  const snapshot = {
    snapshot: { generation: "g", watermarkSeq: "1", runs: [], tasks: [], approvals: [],
      questions: [{ id: "q", dispatchId: "d", revision: "1", body: "Question", status: "open" }] },
    deviceCapabilities: { observe: true, reply: true, approve: false, operate: false },
    deviceAuthorityRevision: "4", replyAuthorityEpoch: "2",
  };
  const calls = vi.spyOn(globalThis, "fetch").mockImplementation(async () => new Response(JSON.stringify(snapshot)));
  render(<OrchestrationPanel instance={paired} online />);
  fireEvent.change(await screen.findByTestId("mobile-orch-draft-q"), { target: { value: "New answer" } });
  fireEvent.click(screen.getByTestId("mobile-orch-answer-q"));
  await waitFor(() => {
    const answer = calls.mock.calls.find(([url]) => String(url).endsWith("/answer"));
    expect(JSON.parse(String(answer?.[1]?.body))).toMatchObject({
      expectedGeneration: "g", replyAuthorityEpoch: "2", questionId: "q", body: "New answer",
    });
  });
});
