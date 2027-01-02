import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import * as qrImage from "../../../lib/mfa/qrImage";
import type { Invitation, Pending, Store } from "../../../lib/storageSecurity";
import { DevicePairing } from "./DevicePairing";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), refresh: vi.fn(), lock: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("../../../stores/vaultStore", () => ({ requireVaultUnlock: mocks.lock }));

const prefixed = (id: string) => "storage-pair-" + id;
const get = (id: string) => screen.getByTestId(prefixed(id));
const has = (id: string) => !!screen.queryByTestId(prefixed(id));
const find = (id: string) => screen.findByTestId(prefixed(id));
const click = (id: string) => fireEvent.click(get(id));
const fill = (id: string, value: string) => fireEvent.change(get(id), { target: { value } });
const fixture = "fixture-only";
const check = "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-AAAA-BBBB";
const request = "55555555-aaaa-bbbb-cccc-dddddddddddd";
const expected = "TAOMNI2/" + request + "/" + check;
const run = async (work: () => Promise<void>) => work();
const next = (state: string) => mocks.invoke.mockResolvedValueOnce({ state });

// Feed the rendered modules to the same on-device decoder used for images.
// A boolean assertion avoids including decoded payloads in failure reports.
async function matchesChallenge(svg: HTMLElement) {
  const size = Number(svg.getAttribute("viewBox")?.split(" ").at(-1));
  const width = size * 4;
  const data = new Uint8Array(width * width).fill(255);
  const path = svg.querySelector("path")?.getAttribute("d") ?? "";
  for (const match of path.matchAll(/M(\d+) (\d+)h(\d+)v1h-\3z/g)) {
    const [x, y, length] = match.slice(1).map(Number);
    for (let row = 0; row < 4; row++) {
      const offset = (y * 4 + row) * width + x * 4;
      data.fill(0, offset, offset + length * 4);
    }
  }
  const values = await qrImage.decodeLumaFrames([{ width, height: width, data }]);
  return values.length === 1 && values[0] === expected;
}

function pending(): Pending {
  return { request, check, expires: Date.now() + 600000, receiver: "trusted-A" };
}

function invitation(): Invitation {
  return { ...pending(), name: "Desktop B", created: Date.now(), platform: "Linux" };
}

function props(overrides: Partial<Store> = {}) {
  const store: Store = {
    id: "store", devices: ["trusted-A"], folder: "folder", generation: 1,
    revision: 1, bound: false, ...overrides,
  };
  return { store, parent: "parent", connection: "connection", disabled: false, run, refresh: mocks.refresh };
}

async function load(incoming: Invitation[] = [invitation()]) {
  mocks.invoke.mockResolvedValueOnce({ incoming, decisions: [] });
  click("requests");
  await find("approve");
}

async function authenticate(action: string) {
  click(action);
  expect(get("password")).toHaveAttribute("type", "password");
  expect(get("submit")).toBeDisabled();
  if (action === "request") fill("name", "Desktop B");
  fill("password", fixture);
  click("submit");
  await waitFor(() => expect(has("dialog")).toBe(false));
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.invoke.mockReset();
  setLocale("en");
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("selects a specific trusted device and emits a QR limited to the original challenge", async () => {
  render(<DevicePairing {...props({ devices: ["trusted-A", "trusted-C"] })} />);
  expect(get("request")).toBeDisabled();
  fill("receiver", "trusted-A");
  mocks.invoke.mockResolvedValueOnce(pending());
  await authenticate("request");
  expect(mocks.invoke).toHaveBeenCalledWith("storage_run", { request: {
    kind: "security", connection: "connection",
    action: { op: "request", parent: "parent", id: "store", receiver: "trusted-A", name: "Desktop B", password: fixture },
  } });
  const qr = await find("qr");
  expect(await matchesChallenge(qr)).toBe(true);
  expect(document.body.textContent?.includes(fixture)).toBe(false);
  expect(get("check").textContent === check).toBe(true);
  fireEvent(window, new Event("blur"));
  expect(has("qr")).toBe(false);
  expect(has("check")).toBe(false);
  click("show");
  next("waiting");
  await authenticate("receive");
  expect(get("status")).toHaveTextContent("Waiting for approval");
  expect(mocks.refresh).not.toHaveBeenCalled();
  next("joined");
  await authenticate("receive");
  expect(get("status")).toHaveTextContent("Device joined");
  expect(has("qr")).toBe(false);
  expect(mocks.refresh).toHaveBeenCalledTimes(1);
});

it("resumes a pending request, cancels it once and returns to the request form", async () => {
  render(<DevicePairing {...props({ pending: pending() })} />);
  expect(has("request")).toBe(false);
  next("cancelled");
  click("cancel-request");
  await find("request");
  expect(get("status")).toHaveTextContent("cancelled");
  expect(has("check")).toBe(false);
  expect(mocks.invoke).toHaveBeenCalledOnce();
  expect(mocks.invoke.mock.calls[0][1].request.action).toEqual({ op: "cancelRequest", parent: "parent", id: "store", request });
});

it("requires a fresh comparison after changing requests, losing focus or refreshing", async () => {
  render(<DevicePairing {...props({ bound: true, device: "trusted-A" })} />);
  const second = { ...invitation(), request: "other", name: "Desktop C" };
  await load([invitation(), second]);
  expect(get("approve")).toBeDisabled();
  click("compared");
  expect(get("approve")).toBeEnabled();
  fill("select", second.request);
  expect(get("approve")).toBeDisabled();
  click("compared");
  fireEvent(window, new Event("blur"));
  click("show");
  expect(get("approve")).toBeDisabled();
  click("compared");
  await load();
  await waitFor(() => expect(has("select")).toBe(false));
  expect(get("approve")).toBeDisabled();
  click("compared");
  click("approve");
  expect(get("password")).toHaveFocus();
  fireEvent.keyDown(get("password"), { key: "Escape", isComposing: true });
  expect(has("dialog")).toBe(true);
  fireEvent.keyDown(get("password"), { key: "Escape" });
  expect(get("approve")).toHaveFocus();
  expect(mocks.invoke).toHaveBeenCalledTimes(2);
  next("approved");
  await authenticate("approve");
  expect(mocks.invoke.mock.calls.at(-1)?.[1].request.action).toEqual({
    op: "decide", id: "store", request, check, approve: true, password: fixture,
  });
  expect(get("decision")).toHaveTextContent("Approved");
  mocks.invoke.mockResolvedValueOnce({ incoming: [], decisions: [{ request, state: "joined" }] });
  click("requests");
  await waitFor(() => expect(get("decision")).toHaveTextContent("Device joined"));
  expect(has("approve")).toBe(false);
});

it("allows an explicit rejection without a match, clearing failed credentials before retry", async () => {
  render(<DevicePairing {...props({ bound: true })} />);
  await load();
  click("reject");
  mocks.invoke.mockRejectedValueOnce("private error detail");
  fill("password", fixture);
  click("submit");
  const error = await screen.findByRole("alert");
  expect(error.textContent?.includes("private error detail")).toBe(false);
  expect(get("password")).toHaveValue("");
  expect(get("password")).toHaveFocus();
  next("rejected");
  fill("password", fixture);
  click("submit");
  expect(await find("decision")).toHaveTextContent("rejected");
  expect(mocks.invoke.mock.calls.at(-1)?.[1].request.action.approve).toBe(false);
});

it("does not approve on image selection, ambiguous QR results or a stale decode", async () => {
  const decode = vi.spyOn(qrImage, "decodeImageBlob");
  const view = render(<DevicePairing {...props({ bound: true })} />);
  await load();
  function choose() {
    const file = new File(["fixture"], "qr.png", { type: "image/png" });
    fireEvent.change(get("file"), { target: { files: [file] } });
  }
  decode.mockResolvedValueOnce([expected, "other"]);
  choose();
  await find("scan-error");
  expect(get("approve")).toBeDisabled();
  decode.mockResolvedValueOnce([expected]);
  choose();
  await find("match");
  expect(get("approve")).toBeEnabled();
  expect(mocks.invoke).toHaveBeenCalledTimes(1);
  let release!: (texts: string[]) => void;
  decode.mockImplementationOnce(() => new Promise((done) => { release = done; }));
  choose();
  expect(get("approve")).toBeDisabled();
  view.rerender(<DevicePairing {...props({ bound: true, id: "other" })} />);
  await act(async () => release([expected]));
  expect(has("match")).toBe(false);
  expect(has("approve")).toBe(false);
});

it("stops camera tracks after a scan and when permission resolves after unmount", async () => {
  const stop = vi.fn();
  const stream = { getTracks: () => [{ stop }] };
  const getUserMedia = vi.fn().mockResolvedValueOnce(stream);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(qrImage, "decodeVideoFrame").mockResolvedValueOnce(expected);
  const view = render(<DevicePairing {...props({ bound: true })} />);
  await load();
  click("camera");
  await find("match");
  expect(stop).toHaveBeenCalledOnce();
  expect(mocks.invoke).toHaveBeenCalledOnce();
  let release!: (value: typeof stream) => void;
  getUserMedia.mockImplementationOnce(() => new Promise((done) => { release = done; }));
  click("camera");
  view.unmount();
  await act(async () => release(stream));
  expect(stop).toHaveBeenCalledTimes(2);
});

it("expires a restored request without sending an approval or keeping a QR visible", async () => {
  vi.useFakeTimers();
  render(<DevicePairing {...props({ pending: { ...pending(), expires: Date.now() + 1000 } })} />);
  click("receive");
  fill("password", fixture);
  await act(async () => { await vi.advanceTimersByTimeAsync(1001); });
  expect(has("dialog")).toBe(false);
  expect(has("qr")).toBe(false);
  expect(get("request")).toBeEnabled();
  expect(mocks.invoke).not.toHaveBeenCalled();
});

it("returns a locked session to the Vault gate and drops a late receive for a different store", async () => {
  const view = render(<DevicePairing {...props({ pending: pending() })} />);
  mocks.invoke.mockRejectedValueOnce("VAULT_LOCKED");
  click("receive");
  fill("password", fixture);
  click("submit");
  await waitFor(() => expect(mocks.lock).toHaveBeenCalledOnce());
  click("cancel");

  let finish!: (value: { state: string }) => void;
  mocks.invoke.mockImplementationOnce(() => new Promise((done) => { finish = done; }));
  click("receive");
  fill("password", fixture);
  click("submit");
  expect(get("submit")).toHaveAttribute("aria-busy", "true");
  expect(get("submit")).toBeDisabled();
  view.rerender(<DevicePairing {...props({ id: "different-store" })} />);
  await act(async () => finish({ state: "joined" }));
  expect(mocks.refresh).not.toHaveBeenCalled();
  expect(has("dialog")).toBe(false);
  expect(get("request")).toBeEnabled();
});

it("falls back to comparing both screens when camera permission is denied", async () => {
  vi.stubGlobal("navigator", { mediaDevices: {
    getUserMedia: vi.fn().mockRejectedValue(new Error("permission denied")),
  } });
  render(<DevicePairing {...props({ bound: true })} />);
  await load();
  click("camera");
  expect(await find("scan-error")).toHaveTextContent("Camera unavailable");
  expect(get("approve")).toBeDisabled();
  click("compared");
  expect(get("approve")).toBeEnabled();
  expect(mocks.invoke).toHaveBeenCalledOnce();
});

it("can resend a missing receipt for an already installed grant after expiry without reissuing a QR", async () => {
  const installed = { ...pending(), expires: Date.now() - 5000, installing: true };
  render(<DevicePairing {...props({ pending: installed })} />);
  expect(has("request")).toBe(false);
  expect(has("cancel-request")).toBe(false);
  expect(has("check")).toBe(false);
  expect(has("qr")).toBe(false);
  expect(get("receive")).toHaveTextContent("Resend join receipt");
  next("joined");
  await authenticate("receive");
  expect(mocks.invoke.mock.calls.at(-1)?.[1].request.action.op).toBe("receive");
  expect(mocks.refresh).toHaveBeenCalledOnce();
});
