import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useState } from "react";
import { WorkspaceActions } from "./WorkspaceActions";
import type { Instance } from "./api";

const instance: Instance = {
  id: "clone-fixture", endpoint: "http://127.0.0.1:8787", token: "token", deviceId: "device", label: "Host",
};
const target = "/authorized/repository";
const generation = "g1";

function Workspace() {
  const [sending, setSending] = useState(false);
  return <WorkspaceActions instance={instance} generation={generation} target={target}
    origins={[]} disabled={sending} setSending={setSending} />;
}

beforeEach(() => sessionStorage.clear());
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function payload(init: RequestInit | undefined) {
  return JSON.parse(String(init?.body));
}

it("starts one managed clone, exposes explicit cancellation and reconciles a terminal receipt", async () => {
  let operationId: string | null = null;
  let state = "running";
  const sent: unknown[] = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    const body = payload(init);
    sent.push(body);
    if (body.action === "clone") operationId = body.operationId;
    if (body.action === "clone_cancel") state = "cancelling";
    if (body.action === "clone_status" && state === "cancelling") state = "cancelled";
    return new Response(JSON.stringify({ action: "cloneJob", operationId, status: state }));
  });
  render(<Workspace />);
  fireEvent.click(screen.getByText(/管理工作区/));
  fireEvent.change(screen.getByLabelText("仓库地址"), { target: { value: "https://example.invalid/team/repo.git" } });
  fireEvent.click(screen.getByTestId("mobile-orch-clone"));
  await screen.findByText(/正在克隆/);
  // A pending host job is not presented as a completed workspace, and the
  // existing clone control remains usable to stop it.
  expect(screen.queryByText(/已准备工作区/)).toBeNull();
  expect(screen.getByTestId("mobile-orch-create")).toBeDisabled();
  expect(screen.getByTestId("mobile-orch-clone")).toBeEnabled();
  fireEvent.click(screen.getByTestId("mobile-orch-clone"));
  await screen.findByText("已取消克隆。", {}, { timeout: 3000 });
  const calls = sent as Array<Record<string, unknown>>;
  expect(calls.filter((body) => body.action === "clone")).toEqual([{
    action: "clone", targetDir: target, expectedGeneration: generation, operationId,
    repoUrl: "https://example.invalid/team/repo.git",
  }]);
  expect(calls.find((body) => body.action === "clone_cancel")).toEqual({
    action: "clone_cancel", targetDir: target, expectedGeneration: generation, operationId,
  });
  expect(calls.filter((body) => body.action === "clone_status").every(
    (body) => body.operationId === operationId && body.expectedGeneration === generation,
  )).toBe(true);
  expect(screen.getByTestId("mobile-orch-create")).toBeEnabled();
});

it.each(["connection lost", "workspace_outcome_unresolved"])("does not replay a clone after %s and checks the exact operation after remount", async (failure) => {
  let operationId: string | null = null;
  const sent: Array<Record<string, unknown>> = [];
  let recovered = false;
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    const body = payload(init);
    sent.push(body);
    if (body.action === "clone") {
      operationId = body.operationId;
      if (failure === "workspace_outcome_unresolved") return new Response(JSON.stringify({error:failure}), {status:409});
      throw new TypeError("connection lost");
    }
    return new Response(JSON.stringify({
      action: "cloneJob", operationId, status: recovered ? "succeeded" : "unknown", destinationExists: recovered,
    }));
  });
  const view = render(<Workspace />);
  fireEvent.click(screen.getByText(/管理工作区/));
  fireEvent.change(screen.getByLabelText("仓库地址"), { target: { value: "https://example.invalid/team/repo.git" } });
  fireEvent.click(screen.getByTestId("mobile-orch-clone"));
  await screen.findByText(/克隆结果尚未确定/);
  expect(screen.queryByText(/已准备工作区/)).toBeNull();
  view.unmount();
  recovered = true;
  render(<Workspace />);
  fireEvent.click(screen.getByText(/管理工作区/));
  await screen.findByText(/已准备工作区/, {}, { timeout: 3000 });
  await waitFor(() => expect(screen.getByTestId("mobile-orch-create")).toBeEnabled());
  expect(sent.filter((body) => body.action === "clone")).toHaveLength(1);
  expect(sent.some((body) => body.action === "clone_status" && body.operationId === operationId)).toBe(true);
});

it("retires an exact missing operation only after a live Core status check, never auto-replays it", async () => {
  const id = "11111111-1111-4111-8111-111111111111";
  sessionStorage.setItem(JSON.stringify(["mobile-clone", instance.id, instance.deviceId, generation, target]), id);
  const sent: Array<Record<string, unknown>> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    const body = payload(init);
    sent.push(body);
    return new Response(JSON.stringify({ action: "cloneJob", operationId: id, status: "idle", destinationExists: false }));
  });
  const view = render(<Workspace />);
  fireEvent.click(screen.getByText(/管理工作区/));
  await screen.findByText("此目录没有已知克隆任务。", {}, { timeout: 3000 });
  expect(sessionStorage.getItem(JSON.stringify(["mobile-clone", instance.id, instance.deviceId, generation, target]))).toBeNull();
  expect(screen.getByTestId("mobile-orch-create")).toBeEnabled();
  expect(sent).toEqual([{ action: "clone_status", targetDir: target, expectedGeneration: generation, operationId: id }]);
  view.unmount();
  render(<Workspace />);
  expect(screen.getByTestId("mobile-orch-create")).toBeEnabled();
  expect(sent).toHaveLength(1);
});

it("reconciles a lost commit receipt without replaying it after remount", async () => {
  let id: string | undefined;
  let recovered = false;
  const sent: Array<Record<string, unknown>> = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    const body = payload(init); sent.push(body);
    if (body.action === "inspect") return new Response(JSON.stringify({ action: "inspect", targetDir: target, headOid: "old", branchRef: "refs/heads/main", worktreeId: "a".repeat(64) }));
    if (body.action === "commit") { id = body.operationId; throw new TypeError("connection lost"); }
    return new Response(JSON.stringify({ action: "commitJob", operationId: id, status: recovered ? "succeeded" : "unknown",
      ...(recovered ? { result: { headOid: "new", committedFiles: ["a.txt"] } } : { publication: { candidateHeadOid: "candidate", branchRef: "refs/heads/main", expectedHeadOid: "old", indexAfterSha256: "a".repeat(64) } }) }));
  });
  const view = render(<Workspace />);
  fireEvent.click(screen.getByTestId("mobile-orch-inspect"));
  await screen.findByText("HEAD · old");
  for (const [label, value] of [["作者", "Dev"], ["邮箱", "dev@example.invalid"], ["提交说明", "Fix"], ["相对路径，每行一个文件", "a.txt"]]) {
    fireEvent.change(screen.getByLabelText(label), { target: { value } });
  }
  fireEvent.click(screen.getByTestId("mobile-orch-commit"));
  await screen.findByText("请核对提交回执后继续。");
  expect(screen.getByTestId("mobile-orch-inspect")).toBeDisabled();
  await screen.findByText(/候选提交：candidate · refs\/heads\/main/);
  expect(sent.filter((row) => row.action === "commit")).toHaveLength(1);
  view.unmount(); recovered = true; render(<Workspace />);
  await screen.findByText(/已提交 new/);
  expect(sent.filter((row) => row.action === "commit")).toHaveLength(1);
  expect(sent.filter((row) => row.action === "commit_status").every((row) => row.operationId === id)).toBe(true);
});

it("requires a complete checkout identity including on unborn branches", async () => {
  vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response(JSON.stringify({
    action: "inspect", targetDir: target, headOid: "UNBORN", branchRef: "refs/heads/new",
  })));
  render(<Workspace />);
  fireEvent.click(screen.getByTestId("mobile-orch-inspect"));
  await screen.findByText(/工作区回执不完整/);
  expect(screen.queryByTestId("mobile-orch-commit")).toBeNull();
});

it("only reconciles an exact candidate on human request, including after cancellation and remount", async () => {
  const id = "11111111-1111-4111-8111-111111111111";
  sessionStorage.setItem(JSON.stringify(["mobile-commit", instance.id, instance.deviceId, target]), id);
  const sent: Array<Record<string, unknown>> = [];
  const publication = { candidateHeadOid: "candidate", branchRef: "refs/heads/main",
    expectedHeadOid: "UNBORN", worktreeId: "b".repeat(64), indexAfterSha256: "a".repeat(64) };
  let status = "running";
  vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    const body = payload(init);
    sent.push(body);
    if (body.action === "commit_cancel") status = "unknown";
    if (body.action === "commit_reconcile") status = "cancelled";
    return new Response(JSON.stringify({ action: "commitJob", targetDir: target, operationId: id, status, publication }));
  });
  const view = render(<Workspace />);
  fireEvent.click(await screen.findByTestId("mobile-orch-commit-cancel"));
  await screen.findByTestId("mobile-orch-commit-reconcile");
  view.unmount();
  render(<Workspace />);
  const button = await screen.findByTestId("mobile-orch-commit-reconcile");
  expect(sent.map((body) => body.action)).toEqual(["commit_status", "commit_cancel", "commit_status"]);
  expect(screen.getByTestId("mobile-orch-inspect")).toBeDisabled();
  fireEvent.click(button);
  await screen.findByText(/已取消提交/);
  expect(sent.at(-1)).toEqual({ action: "commit_reconcile", operationId: id, targetDir: target,
    expectedGeneration: generation, candidateHeadOid: "candidate" });
  expect(screen.getByTestId("mobile-orch-inspect")).toBeEnabled();
});
