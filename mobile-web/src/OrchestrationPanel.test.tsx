import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { OrchestrationPanel } from "./OrchestrationPanel";
import type { Instance } from "./api";

const instance: Instance = {
  id: "inst-1",
  endpoint: "http://127.0.0.1:8787",
  label: "Dev Host",
  token: "tok-123",
  deviceId: "dev-1",
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Mobile OrchestrationPanel (TASK-19)", () => {
  it("preserves question drafts offline while strictly disabling approvals offline and allows handover online", async () => {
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
    });
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(() =>
      Promise.resolve(
        new Response(payload, { status: 200, headers: { "Content-Type": "application/json" } }),
      ),
    );

    const { rerender } = render(<OrchestrationPanel instance={instance} online={false} />);
    await screen.findByTestId("mobile-orch-approval-appr-1");

    // Offline: approval buttons disabled, draft editable and preserved!
    expect(screen.getByTestId("mobile-orch-allow-appr-1")).toBeDisabled();
    expect(screen.getByTestId("mobile-orch-offline-guard")).toBeInTheDocument();
    fireEvent.change(screen.getByTestId("mobile-orch-draft-q-1"), { target: { value: "Keep 24h" } });
    expect(screen.getByTestId("mobile-orch-answer-q-1")).toBeDisabled();

    // Come back online: draft preserved, approval NOT auto-sent, handover works.
    rerender(<OrchestrationPanel instance={instance} online={true} />);
    expect(screen.getByTestId("mobile-orch-draft-q-1")).toHaveValue("Keep 24h");
    expect(screen.getByTestId("mobile-orch-allow-appr-1")).toBeEnabled();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("mobile-orch-handover-run-1"));
    await waitFor(() => expect(screen.getByTestId("mobile-orch-status")).toHaveTextContent("桌面"));
  });
});
