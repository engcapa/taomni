import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { OrchestrationPanel } from "./OrchestrationPanel";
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
            preview: { target: "cb.ts", summary: "edit" },
          },
        ],
        questions: [
          { id: "q-1", dispatchId: "d-1", revision: "1", body: "Use 24h?", status: "open" },
        ],
      },
      deviceCapabilities: { observe: true, reply: true, approve: true, operate: true },
      authorizedWorkspaceRoots: ["/srv/profile/mobile-workspaces", "/srv/profile/extra-root"],
    });
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(() =>
      Promise.resolve(
        new Response(payload, { status: 200, headers: { "Content-Type": "application/json" } }),
      ),
    );

    const { rerender, unmount } = render(<OrchestrationPanel instance={instance} online={false} />);
    await screen.findByTestId("mobile-orch-approval-appr-1");

    // Offline: approval buttons disabled, draft editable and persisted to localStorage!
    expect(screen.getByTestId("mobile-orch-allow-appr-1")).toBeDisabled();
    expect(screen.getByTestId("mobile-orch-offline-guard")).toBeInTheDocument();
    fireEvent.change(screen.getByTestId("mobile-orch-draft-q-1"), { target: { value: "Keep 24h" } });
    expect(screen.getByTestId("mobile-orch-answer-q-1")).toBeDisabled();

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
    fireEvent.click(screen.getByTestId("mobile-orch-handover-run-1"));
    await waitFor(() => expect(screen.getByTestId("mobile-orch-status")).toHaveTextContent("/srv/profile/extra-root"));
    const handoverReq = fetchMock.mock.calls.find(([url]) => String(url).endsWith("/orchestration/workspace"));
    expect(JSON.parse(String(handoverReq?.[1]?.body))).toEqual({
      action: "handover",
      targetDir: "/srv/profile/extra-root",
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
