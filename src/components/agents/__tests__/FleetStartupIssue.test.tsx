import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it("offers only offline review guidance on a profile failure and retries subscription without a write", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=profile-review");
  render(<AgentsPlatformView />);
  const help = await screen.findByTestId("fleet-profile-help");
  expect(help).toHaveTextContent("profile-privacy --profile-dir");
  expect(help).toHaveTextContent("--include-profile-root");
  expect(help).toHaveTextContent("Do not delete the lock");
  expect(help).toHaveTextContent("The preview only reads permissions and file details.");
  expect(help).toHaveTextContent("sign in again, or you update the CLI");
  expect(help).toHaveTextContent("Use the latest review for this folder and scope.");
  expect(help.querySelector("code")).not.toHaveTextContent("--confirm-review");
  expect(help.querySelector("button, a, input, textarea")).toBeNull();
  expect(help).toHaveTextContent("Insert --worker-leases after profile-privacy and omit --include-profile-root");
  expect(help).toHaveTextContent("changeFiles and changeDirectories");
  expect(help).toHaveTextContent("--worker-leases --next-batch on both calls");
  expect(help).toHaveTextContent("selectedWorkers and remainingWorkers");
  expect(help).toHaveTextContent("until both change counts are zero");
  expect(help).toHaveTextContent("review it separately with --agent-safety-copy");
  expect(help).toHaveTextContent("Keep any pending restore or journal");
  expect(screen.getByTestId("agents-dispatch-open")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(help).toHaveTextContent("可信备份");
  expect(help).toHaveTextContent("预览仅读取权限和文件信息");
  expect(help).toHaveTextContent("重新登录 Windows 或更新了 CLI，请重新预览");
  expect(help).toHaveTextContent("当前目录和范围的最新 review 值");
  expect(help).toHaveTextContent("单独检查旧 Worker 租约");
  expect(help).toHaveTextContent("每批完成后重新预览");
  expect(help).toHaveTextContent("单独用 --agent-safety-copy");
  expect(help).toHaveTextContent("保留待恢复资料和日志");
  expect(help).toHaveTextContent("--worker-leases --next-batch");
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  fireEvent.click(screen.getByTestId("fleet-reconnect"));
  await screen.findByTestId("fleet-task-item-T-141");
  expect(screen.queryByTestId("fleet-profile-help")).toBeNull();
  expect(invoke.mock.calls.filter(([name]) => name === "orchestration_request" || name === "orchestration_cli")).toHaveLength(0);
});

it("does not offer a profile ACL change for an ordinary writer conflict", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=writer-busy");
  render(<AgentsPlatformView />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Another instance holds");
  expect(screen.queryByTestId("fleet-profile-help")).toBeNull();
  expect(screen.getByTestId("agents-dispatch-open")).toBeDisabled();
});

it.each([new Error("sqlite error at /private/secret"), JSON.stringify({
  code: "INVALID_INPUT", messageKey: "orch.error.windowsProfileReview", details: { path: "/private/secret" },
}), "{private", null])("redacts unexpected errors before placing them in the store", async (failure) => {
  invoke.mockRejectedValueOnce(failure);
  render(<AgentsPlatformView />);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("The Agent service could not connect");
  expect(alert).not.toHaveTextContent("private");
  expect(fleet.getState().error).toBe("orch.error.runtimeUnavailable");
  expect(fleet.getState().connected).toBe(false);
});
