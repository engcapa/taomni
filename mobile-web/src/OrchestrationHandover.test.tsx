import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { OrchestrationPanel } from "./OrchestrationPanel";
import type { Instance } from "./api";

const device: Instance = {
  id: "test", label: "Test", endpoint: "https://host.invalid", deviceId: "phone", token: "fixture",
};
const withdraw = "mobile-orch-handover-withdraw";
const status = "mobile-orch-handover-status";
const feedback = "mobile-orch-status";
const response = (value: unknown, code = 200) => new Response(JSON.stringify(value), { status: code });
const receipt = { id: "request", runId: "run", state: "revoked", direction: "desktop" };
const posted = { action: "handover", target: "desktop", id: "request", runId: "run", targetDir: "/allowed/project" };

function host() {
  const transfer = {
    id: "request", direction: "desktop", state: "pending", targetDir: "/allowed/project", expires: Date.now() + 300000,
  };
  const run = { id: "run", projectId: "offline", objective: "Review", state: "active",
    mobileHandover: transfer as typeof transfer | null };
  const capabilities = { observe: true, operate: true, reply: false, approve: false };
  const snapshot = {
    snapshot: { generation: "gen", watermarkSeq: "3", tasks: [], approvals: [], questions: [], runs: [run] },
    deviceCapabilities: capabilities, deviceAuthorityRevision: "7", authorizedWorkspaceRoots: ["/allowed", "/other"],
  };
  const post = vi.fn(async (_init?: RequestInit) => response(receipt));
  const read = vi.fn(async () => response(snapshot));
  vi.spyOn(globalThis, "fetch").mockImplementation(async (url, init) => {
    if (String(url).endsWith("/orchestration/snapshot")) return read();
    if (String(url).endsWith("/orchestration/workspace")) return post(init);
    throw new Error("Unexpected request");
  });
  return { transfer, run, snapshot, capabilities, read, post };
}

function deferred() {
  let resolve!: (response: Response) => void;
  const promise = new Promise<Response>((done) => { resolve = done; });
  return { promise, resolve };
}

beforeEach(() => { localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe("R2823–2825 phone handover", () => {
  it("withdraws from the original run card regardless of the currently entered workspace", async () => {
    const { transfer, post, read } = host();
    post.mockImplementationOnce(async () => {
      transfer.state = "revoked";
      return response(receipt);
    });
    render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    fireEvent.change(screen.getByTestId("mobile-orch-workspace-select"), { target: { value: "/other" } });
    fireEvent.change(screen.getByTestId("mobile-orch-folder"), { target: { value: "new" } });
    const button = screen.getByRole("button", { name: "撤回桌面交接" });
    expect(button).toHaveAccessibleDescription(/Review.*等待桌面确认/);
    button.focus();
    fireEvent.click(button);
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent("已撤回"));
    expect(screen.getByTestId(status)).toHaveFocus();
    expect(screen.queryByTestId(withdraw)).toBeNull();
    expect(screen.getByTestId(feedback)).toHaveTextContent("已撤回");
    expect(post).toHaveBeenCalledTimes(1);
    expect(JSON.parse(String(post.mock.calls[0][0]?.body))).toEqual({
      action: "handover_withdraw", expectedGeneration: "gen", runId: "run", targetDir: "/allowed/project", handoverId: "request",
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(JSON.stringify(localStorage)).not.toContain("/allowed/project");
  });

  it("leaves focus at the user's new control while the authenticated read completes", async () => {
    const { transfer, read, snapshot } = host();
    const pending = deferred();
    render(<OrchestrationPanel instance={device} online />);
    const button = await screen.findByTestId(withdraw);
    read.mockReturnValueOnce(pending.promise);
    button.focus();
    fireEvent.click(button);
    const refresh = screen.getByTestId("mobile-orch-refresh");
    await waitFor(() => expect(refresh).toBeEnabled());
    refresh.focus();
    transfer.state = "revoked";
    await act(async () => { pending.resolve(response(snapshot)); await pending.promise; });
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent("已撤回"));
    expect(refresh).toHaveFocus();
  });

  it("never credits a malformed withdrawal receipt and permits an explicit retry only after rereading pending", async () => {
    const { post, read, transfer } = host();
    post.mockResolvedValueOnce(response({ ...receipt, id: "unrelated" }));
    render(<OrchestrationPanel instance={device} online />);
    fireEvent.click(await screen.findByTestId(withdraw));
    await waitFor(() => expect(screen.getByTestId(feedback)).toHaveTextContent("仍待确认"));
    expect(post).toHaveBeenCalledTimes(1);
    expect(read).toHaveBeenCalledTimes(2);
    expect(screen.getByTestId(withdraw)).toBeEnabled();
    post.mockImplementationOnce(async () => {
      transfer.state = "revoked";
      return response(receipt);
    });
    fireEvent.click(screen.getByTestId(withdraw));
    await waitFor(() => expect(screen.getByTestId(feedback)).toHaveTextContent("已撤回"));
    expect(post).toHaveBeenCalledTimes(2);
    expect(read).toHaveBeenCalledTimes(3);
  });

  it("discards the old transfer on capability denial and waits for deliberate resynchronization", async () => {
    const { post, read } = host();
    post.mockResolvedValueOnce(response({ error: "capability_denied" }, 403));
    render(<OrchestrationPanel instance={device} online />);
    fireEvent.click(await screen.findByTestId(withdraw));
    await screen.findByTestId("mobile-orch-error");
    expect(screen.queryByTestId(withdraw)).toBeNull();
    expect(screen.queryByText(/\/allowed\/project/)).toBeNull();
    expect(read).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("mobile-orch-refresh"));
    expect(await screen.findByTestId(withdraw)).toBeEnabled();
    expect(post).toHaveBeenCalledTimes(1);
  });

  it.each(["accepted", "rejected"])("rereads the desktop's earlier %s decision on a withdrawal conflict", async state => {
    const { transfer, post } = host();
    post.mockImplementationOnce(async () => {
      transfer.state = state;
      return response({ error: "handover_target_conflict" }, 409);
    });
    render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    fireEvent.click(screen.getByTestId(withdraw));
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent(state === "accepted" ? "桌面已接收" : "桌面已拒绝"));
    expect(screen.queryByTestId(withdraw)).toBeNull();
    expect(screen.queryByText(/已撤回/)).toBeNull();
    expect(post).toHaveBeenCalledTimes(1);
  });

  it("aborts an in-flight action when offline and never lets a late reply undo the reconnected snapshot", async () => {
    const { transfer, post, read } = host();
    const pending = deferred();
    post.mockReturnValueOnce(pending.promise);
    const view = render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    fireEvent.click(screen.getByTestId(withdraw));
    expect(screen.getByTestId(withdraw)).toBeDisabled();
    view.rerender(<OrchestrationPanel instance={device} online={false} />);
    expect(post.mock.calls[0][0]?.signal?.aborted).toBe(true);
    expect(screen.getByTestId(withdraw)).toBeDisabled();
    expect(screen.getByTestId(feedback)).toHaveTextContent("尚未核实");
    transfer.state = "accepted";
    // A new socket hello advances the notice even if the host authority is unchanged.
    view.rerender(<OrchestrationPanel instance={device} online authorityChange={1} />);
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent("桌面已接收"));
    expect(screen.getByTestId(feedback)).toHaveTextContent("已核对原交接");
    expect(screen.getByTestId("mobile-orch-refresh")).toBeEnabled();
    await act(async () => { pending.resolve(response(receipt)); await pending.promise; });
    expect(read).toHaveBeenCalledTimes(2);
    expect(post).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/已撤回/)).toBeNull();
  });

  it("does not let a delayed outgoing response start a stale refresh during a disconnect", async () => {
    const { run, post, read } = host();
    run.mobileHandover = null;
    const pending = deferred();
    post.mockReturnValueOnce(pending.promise);
    const view = render(<OrchestrationPanel instance={device} online />);
    fireEvent.change(await screen.findByTestId("mobile-orch-folder"), { target: { value: "project" } });
    fireEvent.click(screen.getByTestId("mobile-orch-handover-run"));
    view.rerender(<OrchestrationPanel instance={device} online={false} />);
    await act(async () => { pending.resolve(response(posted)); await pending.promise; });
    expect(read).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/已请求接续/)).toBeNull();
    expect(screen.getByTestId(feedback)).toHaveTextContent("尚未核实");
    expect(screen.getByTestId("mobile-orch-handover-run")).toBeDisabled();
    expect(post).toHaveBeenCalledTimes(1);
  });

  it.each([{ ...posted, runId: "another" }, { ...posted, targetDir: "/private/unreviewed" },
    { ...posted, id: "" }, { ...posted, target: "mobile" }, {}])("does not claim completion from an unrelated offer receipt %#", async invalid => {
    const { run, post, read } = host();
    run.mobileHandover = null;
    post.mockResolvedValueOnce(response(invalid));
    render(<OrchestrationPanel instance={device} online />);
    fireEvent.change(await screen.findByTestId("mobile-orch-folder"), { target: { value: "project" } });
    fireEvent.click(screen.getByTestId("mobile-orch-handover-run"));
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    expect(screen.queryByText(/已请求接续|private\/unreviewed/)).toBeNull();
    expect(screen.getByTestId(feedback)).toHaveTextContent("尚未核实");
    expect(post).toHaveBeenCalledTimes(1);
  });

  it("keeps a lost decision unconfirmed through a failed read and recovers by refresh without replay", async () => {
    const { transfer, post, read } = host();
    transfer.direction = "mobile";
    post.mockRejectedValueOnce(new TypeError("lost reply"));
    render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    read.mockRejectedValueOnce(new TypeError("offline"));
    fireEvent.click(screen.getByTestId("mobile-orch-handover-accept"));
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    expect(screen.getByTestId("mobile-orch-handover-accept")).toBeDisabled();
    expect(screen.getByTestId(feedback)).toHaveTextContent("尚未核实");
    transfer.state = "accepted";
    fireEvent.click(screen.getByTestId("mobile-orch-refresh"));
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent("手机已接收"));
    expect(screen.queryByText(/尚未核实/)).toBeNull();
    expect(post).toHaveBeenCalledTimes(1);
  });

  it.each(["id", "target", "generation", "authority"])("does not credit another %s on a refreshed snapshot", async change => {
    const { transfer, post, snapshot } = host();
    post.mockImplementationOnce(async () => {
      if (change === "id") transfer.id = "next";
      if (change === "target") transfer.targetDir = "/other/next";
      if (change === "generation") snapshot.snapshot.generation = "g2";
      if (change === "authority") snapshot.deviceAuthorityRevision = "8";
      transfer.state = "accepted";
      return response(receipt);
    });
    render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    fireEvent.click(screen.getByTestId(withdraw));
    await waitFor(() => expect(screen.getByTestId(status)).toHaveTextContent("桌面已接收"));
    expect(screen.queryByText(/已撤回/)).toBeNull();
    expect(screen.getByTestId(feedback)).toHaveTextContent("尚未核实");
  });

  it("never restores the previous device scope from a late response after loss of operate", async () => {
    const { capabilities, run, post, read } = host();
    const late = deferred();
    post.mockReturnValueOnce(late.promise);
    const view = render(<OrchestrationPanel instance={device} online />);
    await screen.findByTestId(status);
    fireEvent.click(screen.getByTestId(withdraw));
    capabilities.operate = false;
    run.mobileHandover = null;
    view.rerender(<OrchestrationPanel instance={device} online authorityChange={1} />);
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    await act(async () => { late.resolve(response(receipt)); await late.promise; });
    expect(screen.queryByTestId(status)).toBeNull();
    expect(screen.queryByTestId(withdraw)).toBeNull();
    expect(screen.queryByText(/已撤回|\/allowed\/project/)).toBeNull();
    expect(post).toHaveBeenCalledTimes(1);
  });

  it.each(["observe", "operate", "missingId", "mobile", "legacy", "expired", "answered"])(
    "hides withdrawal in the %s case", async condition => {
      const { transfer, capabilities, post } = host();
      if (condition === "observe") capabilities.observe = false;
      if (condition === "operate") capabilities.operate = false;
      if (condition === "missingId") transfer.id = "";
      if (condition === "mobile") transfer.direction = "mobile";
      if (condition === "legacy") transfer.direction = "";
      if (condition === "expired") transfer.state = "expired";
      if (condition === "answered") transfer.state = "accepted";
      render(<OrchestrationPanel instance={device} online />);
      await screen.findByTestId("mobile-orch-run-run");
      expect(screen.queryByTestId(withdraw)).toBeNull();
      if (condition === "observe" || condition === "operate") expect(screen.queryByTestId(status)).toBeNull();
      expect(post).not.toHaveBeenCalled();
    });
});
