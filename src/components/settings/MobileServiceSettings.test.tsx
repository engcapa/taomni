import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { MobileServiceSettings } from "./MobileServiceSettings";

const ipc = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));
vi.mock("../../lib/mfa/qrSvg", () => ({ qrSvgModel: async () => ({ size: 21, path: "M0 0h1v1H0z" }) }));
vi.mock("./FeishuAdapterSettings", () => ({ FeishuAdapterSettings: () => null }));

const initial = () => ({ enabled: false, address: null as string | null, failed_attempts: 2, devices: [] as { device_id: string; label: string; origin: string | null; last_used_at: number }[] });

beforeEach(() => {
  setLocale("en");
  ipc.mockImplementation(async command => command === "mobile_listener_get" ? { allowed_hosts: [], allow_all_hosts: false } : initial());
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  setLocale("en");
});

it("translates disabled settings immediately without resetting edited listener options", async () => {
  render(<MobileServiceSettings />);
  await screen.findByText("Mobile remote");
  expect(screen.getByTestId("mobile-settings-status")).toHaveTextContent("Disabled · No listening port");
  expect(screen.getByTestId("mobile-settings-toggle")).toHaveTextContent("Enable mobile service");
  expect(screen.getByTestId("mobile-settings")).not.toHaveTextContent(/[一-鿿]/);
  fireEvent.change(screen.getByTestId("mobile-settings-port"), { target: { value: "9876" } });
  fireEvent.click(screen.getByTestId("mobile-settings-lan"));

  act(() => setLocale("zh-CN"));
  expect(screen.getByRole("heading", { name: "移动服务" })).toBeInTheDocument();
  expect(screen.getByTestId("mobile-settings-status")).toHaveTextContent("已关闭 · 无监听端口");
  expect(screen.getByTestId("mobile-settings-port")).toHaveValue(9876);
  expect(screen.getByTestId("mobile-settings-lan")).toBeChecked();
  expect(screen.getByTestId("mobile-settings")).toHaveTextContent("保险库主密码仅在本机输入");
  expect(screen.getByTestId("mobile-settings")).toHaveTextContent("暂无已配对设备");
});

it("localizes pairing, device metadata and counters while keeping native actions unchanged", async () => {
  const status = { ...initial(), enabled: true, address: "127.0.0.1:8787", devices: [{ device_id: "phone", label: "QA Phone", origin: null, last_used_at: 1700000000 }] };
  ipc.mockImplementation(async (command) => command === "mobile_pairing_code" ? "QA-PAIR-CODE"
    : command === "mobile_listener_get" ? { allowed_hosts: [], allow_all_hosts: false } : status);
  render(<MobileServiceSettings />);
  await screen.findByText("Running · 127.0.0.1:8787");
  expect(screen.getByTestId("mobile-settings-failures")).toHaveTextContent("Failed pairing attempts: 2");
  expect(screen.getByTestId("mobile-settings-device")).toHaveTextContent("Non-browser");
  fireEvent.change(screen.getByTestId("mobile-settings-endpoint"), { target: { value: "https://pc.example.com" } });
  fireEvent.click(screen.getByTestId("mobile-settings-pair"));
  expect(await screen.findByRole("img", { name: "Phone pairing QR code" })).toBeInTheDocument();
  expect(screen.getByTestId("mobile-settings-code")).toHaveTextContent("QA-PAIR-CODE");

  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("mobile-settings-failures")).toHaveTextContent("配对失败计数：2");
  expect(screen.getByRole("img", { name: "手机配对二维码" })).toBeInTheDocument();
  expect(screen.getByTestId("mobile-settings-code")).toHaveTextContent("QA-PAIR-CODE");
  expect(screen.getByTestId("mobile-settings-endpoint")).toHaveValue("https://pc.example.com");
  fireEvent.click(screen.getByTestId("mobile-settings-revoke"));
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("mobile_revoke", { deviceId: "phone" }));
});

it("reflects and toggles the explicit screen capture setting", async () => {
  const status = { ...initial(), allow_screen_capture: false, allow_open_sessions: false };
  ipc.mockImplementation(async (command, args?: { enabled?: boolean }) => {
    if (command === "mobile_listener_get") return { allowed_hosts: [], allow_all_hosts: false };
    if (command === "mobile_set_screen_capture") {
      status.allow_screen_capture = Boolean(args?.enabled);
      return status.allow_screen_capture;
    }
    return { ...status };
  });
  render(<MobileServiceSettings />);
  const toggle = await screen.findByTestId("mobile-settings-screen-capture");
  expect(toggle).not.toBeChecked();
  fireEvent.click(toggle);
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("mobile_set_screen_capture", { enabled: true }));
  await waitFor(() => expect(toggle).toBeChecked());
});

it("does not advertise a disabled service or allow Start from the initial unconfirmed reading", async () => {
  let finish!: (v: ReturnType<typeof initial>) => void;
  ipc.mockImplementation(async command => command === "mobile_status" ? new Promise(resolve => { finish = resolve; })
    : { allowed_hosts: [], allow_all_hosts: false });
  render(<MobileServiceSettings />);
  const status = screen.getByTestId("mobile-settings-status"), toggle = screen.getByTestId("mobile-settings-toggle");
  expect(status).not.toHaveTextContent("Disabled");
  expect(toggle).toBeDisabled();
  fireEvent.click(toggle);
  expect(ipc.mock.calls.some(([cmd]) => cmd === "mobile_start" || cmd === "mobile_stop")).toBe(false);
  await act(async () => finish(initial()));
  expect(status).toHaveTextContent("Disabled · No listening port");
  expect(toggle).toBeEnabled();
});

it("requires a real port draft, preserves blank or invalid input and never turns blank into automatic port zero", async () => {
  render(<MobileServiceSettings />);
  await screen.findByText("Disabled · No listening port");
  const port = screen.getByTestId("mobile-settings-port"), toggle = screen.getByTestId("mobile-settings-toggle");
  for (const value of ["", "65536", "-1"]) {
    fireEvent.change(port, { target: { value } });
    expect(port).toHaveValue(value === "" ? null : Number(value));
    expect(toggle).toBeDisabled();
    fireEvent.click(toggle);
  }
  fireEvent.change(port, { target: { value: "0" } });
  expect(port).toHaveValue(0);
  expect(toggle).toBeEnabled();
  expect(ipc.mock.calls.some(([cmd]) => cmd === "mobile_start" || cmd === "mobile_stop")).toBe(false);
});

it.each([true, false])("does not let an old passive read contradict a newer explicit service change: previously running=%s", async (enabled) => {
  const stale = { ...initial(), enabled, address: enabled ? "127.0.0.1:9000" : null };
  const next = { ...initial(), enabled: !enabled, address: enabled ? null : "127.0.0.1:9001" };
  let reads = 0, release!: (v: ReturnType<typeof initial>) => void;
  ipc.mockImplementation(async (cmd) => {
    if (cmd === "mobile_status") return ++reads === 1 ? stale : new Promise(resolve => { release = resolve; });
    if (cmd === "mobile_start" || cmd === "mobile_stop") return next;
    return { allowed_hosts: [], allow_all_hosts: false };
  });
  const interval = vi.spyOn(globalThis, "setInterval");
  try {
    render(<MobileServiceSettings />);
    await screen.findByText(enabled ? "Running · 127.0.0.1:9000" : "Disabled · No listening port");
    const tick = interval.mock.calls.find(([, ms]) => ms === 3000)?.[0];
    expect(typeof tick).toBe("function");
    act(() => (tick as () => void)());
    expect(reads).toBe(2);
    fireEvent.click(screen.getByTestId("mobile-settings-toggle"));
    const expected = enabled ? "Disabled · No listening port" : "Running · 127.0.0.1:9001";
    await screen.findByText(expected);
    await act(async () => release(stale));
    expect(screen.getByTestId("mobile-settings-status")).toHaveTextContent(expected);
    expect(ipc.mock.calls.filter(([cmd]) => cmd === "mobile_start" || cmd === "mobile_stop")).toHaveLength(1);
  } finally { interval.mockRestore(); }
});

it("retains a way to stop the last known running listener when a manual read is inconclusive", async () => {
  const running = { ...initial(), enabled: true, address: "127.0.0.1:9000" };
  let reads = 0;
  ipc.mockImplementation(async (cmd) => {
    if (cmd === "mobile_status") return ++reads === 1 ? running : { ...initial(), enabled: true, address: null };
    if (cmd === "mobile_stop") return initial();
    return { allowed_hosts: [], allow_all_hosts: false };
  });
  render(<MobileServiceSettings />);
  await screen.findByText("Running · 127.0.0.1:9000");
  fireEvent.click(screen.getByTestId("mobile-settings-refresh"));
  await screen.findByText(/Current listener status could not be confirmed/);
  expect(screen.getByTestId("mobile-settings-toggle")).toBeEnabled();
  expect(screen.getByTestId("mobile-settings-screen-capture")).toBeDisabled();
  expect(ipc.mock.calls.some(([cmd]) => cmd === "mobile_start" || cmd === "mobile_stop")).toBe(false);
  fireEvent.click(screen.getByTestId("mobile-settings-toggle"));
  await screen.findByText("Disabled · No listening port");
  expect(ipc.mock.calls.filter(([cmd]) => cmd === "mobile_stop")).toHaveLength(1);
  expect(ipc.mock.calls.some(([cmd]) => cmd === "mobile_start")).toBe(false);
});

it("recovers an initial unavailable read through the visible Refresh action without starting or pairing", async () => {
  let reads = 0;
  ipc.mockImplementation(async (cmd) => {
    if (cmd === "mobile_status") {
      if (++reads === 1) throw Error("listener_status_unconfirmed");
      return initial();
    }
    return { allowed_hosts: [], allow_all_hosts: false };
  });
  render(<MobileServiceSettings />);
  await screen.findByText(/Current listener status could not be confirmed/);
  expect(screen.getByTestId("mobile-settings-error")).toHaveTextContent("listener_status_unconfirmed");
  expect(screen.getByTestId("mobile-settings-toggle")).toBeDisabled();
  fireEvent.click(screen.getByTestId("mobile-settings-refresh"));
  await screen.findByText("Disabled · No listening port");
  expect(screen.queryByTestId("mobile-settings-error")).toBeNull();
  expect(ipc.mock.calls.some(([cmd]) => ["mobile_start", "mobile_stop", "mobile_pairing_code"].includes(cmd))).toBe(false);
});
