import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { PrimaryNavigationRail } from "../../sidebar/PrimaryNavigationRail";
import { GlobalCommandModal } from "../../search/GlobalCommandModal";
import { useAgentsStore } from "../../../stores/agentsStore";
import { useAppStore } from "../../../stores/appStore";
import { useOrchestrationStore } from "../../../stores/orchestrationStore";
import { useVaultStore } from "../../../stores/vaultStore";
import { useSessionStore } from "../../../stores/sessionStore";
import {
  DEFAULT_WORKSPACE_ID,
  useWorkspacePlatformStore,
} from "../../../stores/workspacePlatformStore";
import { useWorkspaceUiStore } from "../../../stores/workspaceUiStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => invokeOrchestration(cmd, args),
}));
import type { SessionConfig } from "../../../lib/ipc";

const session: SessionConfig = {
  id: "sess-ssh",
  name: "prod-api-01",
  session_type: "SSH",
  group_path: "Prod",
  host: "10.0.0.10",
  port: 22,
  username: "root",
  auth_method: "Password",
  options_json: "{}",
  created_at: 1,
  updated_at: 1,
  last_connected_at: null,
  sort_order: 0,
};

beforeEach(() => {
  window.localStorage.clear();
  resetOrchestrationStub();
  useOrchestrationStore.setState(useOrchestrationStore.getInitialState(), true);
  useAgentsStore.setState({ tasks: [], selectedTaskId: null });
  useWorkspacePlatformStore.getState().reloadFromStorage();
  useWorkspacePlatformStore.getState().addRootFolder(DEFAULT_WORKSPACE_ID, { path: "/preview", name: "preview" });
  useWorkspaceUiStore.setState({ fsModal: null, sessionPickerOpen: false, sessionPickerWorkspaceId: null, globalSearchOpen: false, agentDispatchOpen: false });
  useAppStore.setState({ activeSideTab: "agents", sidebarCollapsed: false, tabs: [], activeTabId: null, statusMessage: "Ready" });
  useSessionStore.setState({ sessions: [session], groups: [], loading: false, selectedSessionId: null, searchQuery: "" });
});

afterEach(() => {
  cleanup();
  useVaultStore.setState(useVaultStore.getInitialState(), true);
  vi.clearAllMocks();
});

describe("Agents platform mode & Fleet Feed", () => {
  it("keeps only the bottom chat entry in the primary rail", () => {
    useAppStore.setState({ activeSideTab: "sessions" });
    render(<PrimaryNavigationRail />);
    expect(screen.queryByTestId("nav-mode-agents")).not.toBeInTheDocument();
    expect(screen.getByTestId("rail-chat-button")).toBeInTheDocument();
    expect(useAgentsStore.getState().tasks).toHaveLength(0);
  });

  it("renders Fleet Feed, approves T-141, annotates diff, answers T-142, and switches to Usage", async () => {
    useVaultStore.setState({ state: "unlocked" });
    render(<AgentsPlatformView />);
    await waitFor(() => expect(screen.getByTestId("fleet-task-item-T-141")).toBeInTheDocument());
    expect(screen.getByTestId("fleet-runtime-health")).toBeInTheDocument();

    // T-141 approval card -> Allow Once.
    expect(screen.getByTestId("fleet-approval-card")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("fleet-approval-allow"));
    await waitFor(() => expect(screen.getByTestId("fleet-approval-status")).toBeInTheDocument());

    // Diff review: add annotation, batch send, resolve.
    fireEvent.change(screen.getByTestId("fleet-diff-note-input"), {
      target: { value: "Keep composite key scoped by merchantId" },
    });
    fireEvent.click(screen.getByTestId("fleet-diff-add-note"));
    expect(screen.getByTestId("fleet-diff-annotation-draft")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("fleet-diff-send-batch"));
    expect(screen.getByTestId("fleet-diff-annotation-sent")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("fleet-diff-resolve-note"));
    expect(screen.getByTestId("fleet-diff-annotation-resolved")).toBeInTheDocument();

    // Select T-142 -> answer question.
    fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
    await waitFor(() => expect(screen.getByTestId("fleet-question-card")).toBeInTheDocument());
    fireEvent.change(screen.getByTestId("fleet-question-input"), { target: { value: "Keep 24h retry cap" } });
    fireEvent.click(screen.getByTestId("fleet-question-submit"));
    await waitFor(() => expect(screen.getByTestId("fleet-question-answered")).toBeInTheDocument());

    // Select T-145 -> handoff preview confirmation.
    fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
    await waitFor(() => expect(screen.getByTestId("fleet-handoff-card")).toBeInTheDocument());
    fireEvent.change(screen.getByTestId("fleet-handoff-target"), { target: { value: "T-147" } });
    fireEvent.change(screen.getByTestId("fleet-handoff-purpose"), { target: { value: "review" } });
    fireEvent.click(screen.getByTestId("fleet-handoff-field-operation"));
    fireEvent.click(screen.getByTestId("fleet-handoff-review"));
    expect(await screen.findByTestId("fleet-handoff-preview")).toHaveTextContent("database");
    fireEvent.click(screen.getByTestId("fleet-handoff-approve"));
    expect(await screen.findByTestId("fleet-handoff-confirmed")).toBeInTheDocument();

    // Select T-146 -> unknown external effect reconciliation.
    fireEvent.click(screen.getByTestId("fleet-task-item-T-146"));
    await waitFor(() => expect(screen.getByTestId("fleet-unknown-card")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("fleet-unknown-confirm"));
    await waitFor(() => expect(screen.getByTestId("fleet-unknown-resolved")).toBeInTheDocument());

    // Switch to Usage & Cost view.
    fireEvent.click(screen.getByTestId("fleet-tab-usage"));
    expect(screen.getByTestId("fleet-usage-view")).toBeInTheDocument();
    expect(screen.getByTestId("usage-total-usd")).toBeInTheDocument();
  });

  it("creates a new run with 3 planned tasks and updates concurrency slots in settings", async () => {
    render(<AgentsPlatformView />);
    await waitFor(() => expect(screen.getByTestId("agents-dispatch-open")).toBeInTheDocument());

    await waitFor(() => expect(screen.getByTestId("agents-dispatch-open")).toBeEnabled());
    fireEvent.click(screen.getByTestId("agents-dispatch-open"));
    expect(screen.getByTestId("fleet-new-run-modal")).toBeInTheDocument();
    expect(screen.getByTestId("fleet-new-run-project")).toHaveValue("");
    fireEvent.change(screen.getByTestId("fleet-new-run-objective"), {
      target: { value: "Add retry metrics to payment callback" },
    });
    expect(screen.getByTestId("fleet-new-run-submit")).toBeDisabled();
    fireEvent.change(screen.getByTestId("fleet-new-run-project"), {
      target: { value: "/srv/taomni/payments-repo" },
    });
    fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
    await waitFor(() => expect(screen.queryByTestId("fleet-new-run-modal")).not.toBeInTheDocument());
    expect(useOrchestrationStore.getState().runs.length).toBeGreaterThanOrEqual(3);
    expect(useOrchestrationStore.getState().tasks.length).toBeGreaterThanOrEqual(8);

    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    expect(screen.getByTestId("fleet-settings-modal")).toBeInTheDocument();
    const slotsInput = screen.getByTestId("fleet-settings-slots-input") as HTMLInputElement;
    fireEvent.change(slotsInput, { target: { value: "" } });
    expect(slotsInput.value).toBe("");
    fireEvent.change(slotsInput, { target: { value: "2" } });
    fireEvent.click(screen.getByTestId("fleet-settings-save"));
    await waitFor(() => expect(useOrchestrationStore.getState().maxConcurrentSlots).toBe(2));
  });

  it("UT-WS-09-04 filters workspaces, sessions and actions in the Ctrl+K palette", async () => {
    useWorkspaceUiStore.getState().openGlobalSearch();
    render(<GlobalCommandModal />);
    expect(screen.getByTestId("global-search-modal")).toBeInTheDocument();
    const input = screen.getByTestId("global-search-input");
    fireEvent.change(input, { target: { value: "prod-api" } });
    const sessionResults = screen.getAllByTestId("global-search-result");
    expect(sessionResults.some((result) => result.dataset.kind === "session")).toBe(true);

    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(useWorkspaceUiStore.getState().globalSearchOpen).toBe(false));
    const workspace = useWorkspacePlatformStore.getState().workspaces.find((entry) => entry.id === DEFAULT_WORKSPACE_ID)!;
    expect(workspace.openTabs.some((tab) => tab.sessionId === "sess-ssh")).toBe(true);
    expect(useAppStore.getState().activeSideTab).toBe("workspaces");
    expect(useAppStore.getState().tabs).toHaveLength(0);
  });

  it("UT-WS-09-05 searches workspaces and tool actions and opens one with Enter", async () => {
    useWorkspaceUiStore.getState().openGlobalSearch();
    render(<GlobalCommandModal />);
    const input = screen.getByTestId("global-search-input");
    fireEvent.change(input, { target: { value: "mfa" } });
    const results = screen.getAllByTestId("global-search-result");
    expect(results.some((result) => result.dataset.resultId === "floating-mfa")).toBe(true);
    fireEvent.click(results.find((result) => result.dataset.resultId === "floating-mfa")!);
    await waitFor(() => expect(useAppStore.getState().floatingMfa.open).toBe(true));

    act(() => useWorkspaceUiStore.getState().openGlobalSearch());
    fireEvent.change(screen.getByTestId("global-search-input"), { target: { value: "Default Workspace" } });
    const workspaceResult = screen.getByTestId("global-search-result");
    expect(workspaceResult.dataset.kind).toBe("workspace");
    fireEvent.keyDown(screen.getByTestId("global-search-input"), { key: "Enter" });
    expect(useAppStore.getState().activeSideTab).toBe("workspaces");
  });

  it("UT-WS-09-06 closes the palette with Escape even when focus left the dialog", () => {
    act(() => useWorkspaceUiStore.getState().openGlobalSearch());
    render(<GlobalCommandModal />);
    expect(screen.getByTestId("global-search-modal")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useWorkspaceUiStore.getState().globalSearchOpen).toBe(false);
    expect(screen.queryByTestId("global-search-modal")).not.toBeInTheDocument();
  });
});
