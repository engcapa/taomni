import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetSettingsModal } from "../FleetSettingsModal";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

const show = () => render(<FleetSettingsModal maxConcurrentSlots={3} onSave={vi.fn()} onClose={vi.fn()} />);
const inspect = () => fireEvent.click(screen.getByTestId("fleet-cli-inspect"));
const consent = () => fireEvent.click(screen.getByTestId("fleet-cli-consent"));
const change = () => screen.getByTestId("fleet-cli-change");
const reply = { path: "/app/taomni-cli", shim: "/profile/cli-bin/taomni-cli", revision: "d".repeat(64) };

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState({ ...fleet.getInitialState(), generation: "g", connected: true, settingsOpen: true, subscriptionId: "primary" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("binds shortcut changes to the reviewed revision and requires fresh consent on removal", async () => {
  show();
  inspect();
  expect(await screen.findByTestId("fleet-cli-change")).toBeDisabled();
  consent();
  fireEvent.click(change());
  await waitFor(() => expect(change()).toHaveTextContent("Remove shortcut"));
  expect(change()).toBeDisabled();
  expect(invoke).toHaveBeenCalledWith("orchestration_cli", { action: "install", revision: "b".repeat(64) });
  consent();
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Shortcut removed");
  expect(change()).toBeDisabled();
  expect(invoke).toHaveBeenCalledWith("orchestration_cli", { action: "remove", revision: "a".repeat(64) });
});

it.each(["temporary", "missing", "foreign"])("protects %s targets", async (state) => {
  show();
  invoke.mockResolvedValueOnce({ ...reply, state, path: state === "missing" ? null : reply.path });
  inspect();
  await screen.findByTestId("fleet-cli-state");
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
});

it("copies only the displayed path and preserves manual selection on clipboard refusal", async () => {
  const writeText = vi.fn().mockRejectedValueOnce(new Error()).mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  show();
  inspect();
  const copy = await screen.findByTestId("fleet-cli-copy");
  fireEvent.click(copy);
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Copy failed");
  expect(writeText).toHaveBeenCalledWith(screen.getByTestId("fleet-cli-path").textContent);
  fireEvent.click(copy);
  await waitFor(() => expect(screen.getByTestId("fleet-cli-note")).toHaveTextContent("CLI path copied"));
});

it("clears stale or failed reviews and does not accept a late result after a profile change", async () => {
  show();
  inspect();
  await screen.findByTestId("fleet-cli-consent");
  consent();
  invoke.mockRejectedValueOnce(new Error("old revision"));
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Unable to verify");
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  let finish!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  inspect();
  expect(screen.getByTestId("fleet-cli-inspect")).toBeDisabled();
  act(() => fleet.setState({ generation: "next" }));
  await act(async () => finish({ ...reply, state: "available" }));
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("fleet-cli-inspect")).toBeNull();
});

it("checks local mutation history without resending or displaying an external success", async () => {
  show();
  // Settings also loads remote policy and mobile status on mount.
  invoke.mockClear();
  const input = screen.getByTestId("fleet-cli-receipt-id");
  const check = screen.getByTestId("fleet-cli-receipt-check");
  const result = screen.getByTestId("fleet-cli-receipt-status");
  const fill = (value: string) => fireEvent.change(input, { target: { value } });
  fill("bad id");
  expect(input).toHaveAttribute("aria-invalid", "true");
  expect(check).toBeDisabled();
  fill("qa-recorded");
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(result).toHaveTextContent("Core recorded"));
  expect(result).toHaveTextContent("separately");
  fill("qa-waiting");
  expect(result).not.toHaveTextContent("Core recorded");
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("unresolved"));
  fill("unknown");
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("No unique"));
  expect(invoke.mock.calls.map(([name]) => name)).toEqual(Array(3).fill("orchestration_cli_receipt"));
});

it("rejects a receipt for another ID, a changed generation or a missing Vault", async () => {
  show();
  // Settings also loads remote policy and mobile status on mount.
  invoke.mockClear();
  const input = screen.getByTestId("fleet-cli-receipt-id");
  const check = screen.getByTestId("fleet-cli-receipt-check");
  const result = screen.getByTestId("fleet-cli-receipt-status");
  fireEvent.change(input, { target: { value: "qa-recorded" } });
  for (const stale of [{ generation: "other", requestId: "qa-recorded" }, { generation: "g", requestId: "other" }]) {
    invoke.mockResolvedValueOnce({ ...stale, state: "recorded" });
    fireEvent.click(check);
    await waitFor(() => expect(result).toHaveTextContent("Could not verify"));
  }
  invoke.mockRejectedValueOnce(new Error("locked"));
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("Could not verify"));
  let complete!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  fireEvent.click(check);
  expect(input).toBeDisabled();
  act(() => fleet.setState({ generation: "changed" }));
  await act(async () => complete({ generation: "g", requestId: "qa-recorded", state: "recorded" }));
  expect(screen.getByTestId("fleet-cli-receipt-status")).toHaveTextContent("last 24 hours");
  expect(screen.getByTestId("fleet-cli-receipt-id")).toHaveValue("");
});

const cliRelease = {
  ok: true, protocol: "taomni.orchestration.contract.v1", cliPairing: "pair:0.0.1:" + "b".repeat(64),
  os: "linux", architecture: "x86_64", agentLlm: true,
};
const line = JSON.stringify(cliRelease);
const pairStatus = () => screen.getByTestId("fleet-cli-pair-status");
const pairInput = () => screen.getByTestId("fleet-cli-pair-input");
const pairCheck = () => screen.getByTestId("fleet-cli-pair-check");
const typeReport = (value: string) => fireEvent.change(pairInput(), { target: { value } });

async function openComparison() {
  show();
  inspect();
  await screen.findByTestId("fleet-cli-pair-input");
}

it("compares the exact public build locally without conferring any shortcut authority", async () => {
  await openComparison();
  expect(screen.getByTestId("fleet-cli-pair-command")).toHaveTextContent("orchestration compatibility --json");
  expect(screen.getByTestId("fleet-cli-pair-target")).toHaveTextContent("0.0.1 · linux · x86_64");
  expect(screen.getByLabelText("Single line of public JSON from the CLI")).toBe(pairInput());
  expect(pairCheck()).toBeDisabled();
  const calls = invoke.mock.calls.length;
  for (const value of [line, line + "\n", line + "\r\n"]) {
    typeReport(value);
    expect(pairCheck()).toBeEnabled();
    fireEvent.click(pairCheck());
    expect(pairStatus()).toHaveTextContent("reported build matches");
    expect(pairStatus()).toHaveTextContent("cannot verify signatures");
    expect(pairCheck()).toBeDisabled();
    expect(pairInput()).toHaveValue("");
    expect(pairInput()).toHaveFocus();
    expect(change()).toBeDisabled();
  }
  expect(invoke.mock.calls).toHaveLength(calls);
  expect(document.body).not.toHaveTextContent(cliRelease.cliPairing);
});

it.each([
  { cliPairing: "pair:0.0.2:" + "b".repeat(64) },
  { cliPairing: "pair:0.0.1:" + "c".repeat(64) },
  { architecture: "aarch64" },
  { os: "windows", agentLlm: false },
  { agentLlm: false },
])("reports a different release %o without changing the installed shortcut", async (other) => {
  await openComparison();
  typeReport(JSON.stringify({ ...cliRelease, ...other }));
  fireEvent.keyDown(pairInput(), { key: "Enter", metaKey: true });
  expect(pairStatus()).toHaveTextContent("local model support differs");
  expect(pairStatus()).toHaveAttribute("role", "alert");
  expect(change()).toBeDisabled();
  expect(pairInput()).toHaveValue("");
  typeReport(line);
  expect(pairStatus()).toHaveTextContent("Paste only");
});

it("rejects malformed, duplicate, overlong or additional data and clears the field", async () => {
  await openComparison();
  const calls = invoke.mock.calls.length;
  for (const value of [
    "not-json", "{}", " " + line, line + "\n\n", line + line,
    line.replace("{", '{"ok":true,'), line.replace('"ok":true', '"ok":1'),
    JSON.stringify({ ...cliRelease, token: "do-not-display" }),
    JSON.stringify({ ...cliRelease, protocol: "v2" }),
    line + " ".repeat(513),
  ]) {
    typeReport(value);
    if (value.length <= 512) fireEvent.click(pairCheck());
    expect(pairStatus()).toHaveTextContent("complete, unchanged JSON line");
    expect(pairInput()).toHaveAttribute("aria-invalid", "true");
    expect(pairInput()).toHaveValue("");
    expect(pairInput()).toHaveFocus();
    expect(document.body).not.toHaveTextContent("do-not-display");
  }
  expect(invoke.mock.calls).toHaveLength(calls);
  typeReport(line);
  fireEvent.keyDown(pairInput(), { key: "Enter", ctrlKey: true });
  expect(pairStatus()).toHaveTextContent("reported build matches");
});

it("retains local edits during IME and clears stale content on Escape, recheck and generation change", async () => {
  await openComparison();
  typeReport(line);
  for (const key of ["Escape", "Enter"]) {
    for (const flags of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
      fireEvent.keyDown(pairInput(), { key, ctrlKey: true, ...flags });
      expect(pairInput()).toHaveValue(line);
    }
  }
  fireEvent.keyDown(pairInput(), { key: "Enter" });
  expect(pairInput()).toHaveValue(line);
  fireEvent.keyDown(pairInput(), { key: "Escape" });
  expect(pairInput()).toHaveValue("");
  typeReport(line);
  fireEvent.click(pairCheck());
  expect(pairStatus()).toHaveTextContent("reported build matches");
  inspect();
  await screen.findByTestId("fleet-cli-pair-input");
  expect(pairStatus()).toHaveTextContent("Paste only");
  typeReport(line);
  act(() => fleet.setState({ generation: "other" }));
  expect(screen.queryByTestId("fleet-cli-pair-input")).toBeNull();
  inspect();
  expect(await screen.findByTestId("fleet-cli-pair-input")).toHaveValue("");
});

it.each([
  null, { ...cliRelease, ok: false }, { ...cliRelease, agentLlm: false },
  { ...cliRelease, cliPairing: "pair:0.0.1:secret" }, { ...cliRelease, leaked: "secret" },
  { ...cliRelease, architecture: "amd64" }, { ...cliRelease, os: "freebsd" },
])("does not compare against an unsupported desktop expectation %o", async (compatibility) => {
  show();
  invoke.mockResolvedValueOnce({ ...reply, state: "available", compatibility });
  inspect();
  await screen.findByTestId("fleet-cli-pair-error");
  expect(screen.queryByTestId("fleet-cli-artifact-input")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-pair-input")).toBeNull();
  expect(document.body).not.toHaveTextContent("secret");
});

it.each(["windows", "macos"])("accepts the platform-specific build on %s", async (os) => {
  const compatibility = { ...cliRelease, os, agentLlm: false, architecture: os === "windows" ? "x86_64" : "aarch64" };
  show();
  invoke.mockResolvedValueOnce({ ...reply, state: "installed", compatibility });
  inspect();
  await screen.findByTestId("fleet-cli-pair-input");
  expect(screen.queryByTestId("fleet-cli-artifact-input")).toBeNull();
  typeReport(JSON.stringify(compatibility));
  fireEvent.click(pairCheck());
  expect(pairStatus()).toHaveTextContent("reported build matches");
  expect(change()).toBeDisabled();
});

const blocked = { ...reply, path: null, compatibility: null, state: "missing", executionIssue: "noExec" };

it.each([
  ["macFile", "macOS could not verify"],
  ["windowsFile", "Windows could not verify"],
  ["noExec", "volume prohibits execution (noexec)"],
  ["access", "account cannot execute"],
  ["changed", "changed during the check"],
  ["unsafe", "ownership, file type or write permission"],
  ["unknown", "could not verify effective access"],
])("withholds the path, comparison and install on a %s diagnostic", async (executionIssue, message) => {
  show();
  invoke.mockResolvedValueOnce({ ...blocked, executionIssue });
  inspect();
  expect(await screen.findByTestId("fleet-cli-execution")).toHaveTextContent(message);
  expect(screen.queryByTestId("fleet-cli-state")).toBeNull();
  for (const id of ["path", "copy", "pair-input", "artifact-input", "change", "consent"]) {
    expect(screen.queryByTestId("fleet-cli-" + id)).toBeNull();
  }
  inspect();
  await screen.findByTestId("fleet-cli-pair-input");
  expect(screen.queryByTestId("fleet-cli-execution")).toBeNull();
  expect(change()).toBeDisabled();
});

it("allows removal of the obsolete owned entry after an execution denial, with fresh consent", async () => {
  show();
  invoke.mockResolvedValueOnce({ ...blocked, state: "stale" });
  inspect();
  await screen.findByTestId("fleet-cli-execution");
  expect(change()).toHaveTextContent("Remove shortcut");
  expect(change()).toBeDisabled();
  consent();
  invoke.mockResolvedValueOnce({ ...blocked, revision: "c".repeat(64) });
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Shortcut removed");
  expect(invoke).toHaveBeenCalledWith("orchestration_cli", { action: "remove", revision: reply.revision });
  expect(screen.getByTestId("fleet-cli-execution")).toHaveTextContent("noexec");
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
});

it("leaves a foreign shortcut untouched and removes previous approval when a later check fails", async () => {
  show();
  inspect();
  await screen.findByTestId("fleet-cli-state");
  consent();
  expect(change()).toBeEnabled();
  invoke.mockResolvedValueOnce({ ...blocked, state: "foreign" });
  inspect();
  await screen.findByTestId("fleet-cli-execution");
  expect(screen.getByTestId("fleet-cli-state")).toBeVisible();
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  inspect();
  await screen.findByTestId("fleet-cli-consent");
  expect(change()).toBeDisabled();
});

it.each([
  { executionIssue: "unexpected" }, { executionIssue: ["noExec"] }, { executionIssue: null },
  { state: "installed", path: reply.path }, { state: "available", path: reply.path },
  { path: reply.path }, { compatibility: cliRelease },
])("rejects contradictory execution replies %o without keeping prior consent", async (extra) => {
  show();
  inspect();
  await screen.findByTestId("fleet-cli-state");
  consent();
  invoke.mockResolvedValueOnce({ ...blocked, ...extra });
  inspect();
  await screen.findByTestId("fleet-cli-note");
  for (const id of ["state", "change", "execution", "copy", "consent", "pair-input"]) {
    expect(screen.queryByTestId("fleet-cli-" + id)).toBeNull();
  }
});

const digestInput = () => screen.getByTestId("fleet-cli-artifact-input");
const digestRead = () => screen.getByTestId("fleet-cli-artifact-check");
const digestStatus = () => screen.getByTestId("fleet-cli-artifact-status");
const digestType = (value: string) => fireEvent.change(digestInput(), { target: { value } });
const fullDigest = "f".repeat(64);
const measured = {
  compatibility: cliRelease, path: "/preview/app/taomni-cli", shim: "/preview/profile/cli-bin/taomni-cli",
  revision: "b".repeat(64), state: "available", artifact: { bytes: 8192, sha256: fullDigest },
};

it("measures only after a separate request and never sends the expected digest or a path", async () => {
  await openComparison();
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
  consent();
  expect(change()).toBeEnabled();
  invoke.mockClear();
  digestInput().focus();
  digestType(fullDigest.toUpperCase());
  for (const detail of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(digestInput(), { key: "Enter", ...detail });
    fireEvent.keyDown(digestInput(), { key: "Escape", ...detail });
  }
  expect(invoke).not.toHaveBeenCalled();
  expect(digestInput()).toHaveValue(fullDigest.toUpperCase());
  fireEvent.keyDown(digestInput(), { key: "Enter" });
  expect(await screen.findByTestId("fleet-cli-artifact-digest")).toHaveTextContent("8192 · SHA-256 " + fullDigest);
  expect(invoke.mock.calls).toEqual([["orchestration_cli", { action: "fingerprint", revision: measured.revision }]]);
  expect(digestStatus()).toHaveTextContent("matches the supplied digest");
  expect(digestStatus()).toHaveTextContent("does not verify a signature");
  expect(digestInput()).toHaveValue("");
  expect(digestInput()).toHaveFocus();
  expect(change()).toBeDisabled();
  fireEvent.click(digestRead());
  await waitFor(() => expect(digestStatus()).toHaveTextContent("Digest only"));
  expect(change()).toBeDisabled();
  inspect();
  await screen.findByTestId("fleet-cli-artifact-input");
  expect(screen.queryByTestId("fleet-cli-artifact-status")).toBeNull();
});

it("keeps malformed, excess and multiline digests local with no silently truncated comparison", async () => {
  await openComparison();
  invoke.mockClear();
  for (const value of ["a".repeat(63), fullDigest + "1", "z".repeat(64), " " + fullDigest]) {
    digestType(value);
    expect(digestRead()).toBeDisabled();
    expect(digestInput()).toHaveAttribute("aria-invalid", "true");
    fireEvent.keyDown(digestInput(), { key: "Enter" });
    fireEvent.keyDown(digestInput(), { key: "Escape" });
    expect(digestInput()).toHaveValue("");
    expect(digestRead()).toBeEnabled();
  }
  expect(fireEvent.paste(digestInput(), { clipboardData: { getData: () => fullDigest + "\n" } })).toBe(false);
  expect(digestRead()).toBeDisabled();
  expect(screen.getByTestId("fleet-cli-artifact-help")).toHaveTextContent("64 hexadecimal characters");
  expect(invoke).not.toHaveBeenCalled();
});

it("leaves a mismatching sibling unapproved while preserving owner removal of a shortcut", async () => {
  await openComparison();
  const owner = () => screen.getByTestId("fleet-cli-consent");
  digestType("0".repeat(64));
  fireEvent.click(digestRead());
  expect(await screen.findByTestId("fleet-cli-artifact-status")).toHaveTextContent("differs");
  expect(digestStatus()).toHaveAttribute("role", "alert");
  expect(owner()).toBeDisabled();
  expect(change()).toBeDisabled();
  digestType(fullDigest);
  fireEvent.click(digestRead());
  await waitFor(() => expect(digestStatus()).toHaveTextContent("matches the supplied digest"));
  expect(owner()).toBeEnabled();
  expect(change()).toBeDisabled();
  consent();
  fireEvent.click(change());
  await waitFor(() => expect(change()).toHaveTextContent("Remove shortcut"));
  digestType("0".repeat(64));
  fireEvent.click(digestRead());
  expect(await screen.findByTestId("fleet-cli-artifact-status")).toHaveTextContent("differs");
  expect(owner()).toBeEnabled();
  consent();
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Shortcut removed");
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
});

it.each([
  { bytes: 0 }, { bytes: 256 * 1024 * 1024 + 1 }, { bytes: 0.5 }, { bytes: "123" },
  { sha256: ["f".repeat(64)] }, { sha256: fullDigest.toUpperCase() }, { sha256: "g".repeat(64) },
  { sha256: fullDigest + "0" }, { detail: "unexpected text" },
])("rejects an invalid measurement %o and discards prior shortcut authority", async (extra) => {
  await openComparison();
  consent();
  invoke.mockResolvedValueOnce({ ...measured, artifact: { ...measured.artifact, ...extra } });
  fireEvent.click(digestRead());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Could not measure");
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
  expect(document.body).not.toHaveTextContent("unexpected text");
});

it.each([
  { path: reply.path }, { shim: reply.shim }, { state: "installed" }, { artifact: undefined },
  { revision: reply.revision }, { compatibility: { ...cliRelease, architecture: "aarch64" } },
])("discards an otherwise valid digest after substitution %o", async (extra) => {
  await openComparison();
  invoke.mockResolvedValueOnce({ ...measured, ...extra });
  fireEvent.click(digestRead());
  await screen.findByTestId("fleet-cli-note");
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
});

it("accepts neither unsolicited nor late measurements and coalesces requests while busy", async () => {
  show();
  invoke.mockResolvedValueOnce(measured);
  inspect();
  await screen.findByTestId("fleet-cli-note");
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
  inspect();
  await screen.findByTestId("fleet-cli-artifact-check");
  let finish!: (value: unknown) => void;
  invoke.mockClear().mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(digestRead());
  expect(digestInput()).toHaveAttribute("readonly");
  expect(digestRead()).toBeDisabled();
  fireEvent.keyDown(digestInput(), { key: "Enter" });
  fireEvent.click(digestRead());
  expect(invoke).toHaveBeenCalledTimes(1);
  act(() => fleet.setState({ generation: "another" }));
  await act(async () => finish(measured));
  expect(screen.queryByTestId("fleet-cli-artifact-digest")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
  inspect();
  await screen.findByTestId("fleet-cli-artifact-check");
  invoke.mockRejectedValueOnce(new Error("locked"));
  fireEvent.click(digestRead());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Unlock the original profile");
  expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
});

const windowsCli = {
  ...measured,
  path: "C:\\Program Files\\Taomni\\taomni-cli.exe", shim: "C:\\Preview\\cli-bin\\taomni-cli.cmd",
  compatibility: { ...cliRelease, os: "windows", agentLlm: false },
};

it.each(["", "\\\\?\\"])("compares Windows installer bytes at the original %s path without accepting a signature", async (prefix) => {
  show();
  const selected = { ...windowsCli, path: prefix + windowsCli.path };
  invoke.mockResolvedValueOnce({ ...selected, artifact: undefined });
  inspect();
  expect(await screen.findByTestId("fleet-cli-artifact-help")).toHaveTextContent("NSIS or MSI");
  expect(screen.getByTestId("fleet-cli-artifact-help")).toHaveTextContent("Authenticode");
  expect(screen.getByTestId("fleet-cli-path")).toHaveTextContent(selected.path);
  invoke.mockClear().mockResolvedValueOnce(selected);
  digestType(fullDigest);
  fireEvent.keyDown(digestInput(), { key: "Enter" });
  expect(await screen.findByTestId("fleet-cli-artifact-status")).toHaveTextContent("matches the supplied digest");
  expect(digestStatus()).toHaveTextContent("does not verify a signature");
  expect(invoke.mock.calls).toEqual([["orchestration_cli", { action: "fingerprint", revision: selected.revision }]]);
  expect(change()).toBeDisabled();
  invoke.mockResolvedValueOnce({ ...selected, compatibility: cliRelease });
  fireEvent.click(digestRead());
  await screen.findByTestId("fleet-cli-note");
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
});

it.each([
  { path: "relative\\taomni-cli.exe" }, { path: "\\\\host\\share\\taomni-cli.exe" },
  { path: "C:\\Preview\\tool.exe" }, { path: "/preview/taomni-cli" },
  { compatibility: { ...windowsCli.compatibility, architecture: "aarch64" } },
  { compatibility: cliRelease },
])("withholds a Windows payload check for a contradictory release %o", async (other) => {
  show();
  invoke.mockResolvedValueOnce({ ...windowsCli, ...other, artifact: undefined });
  inspect();
  await screen.findByTestId("fleet-cli-state");
  expect(screen.queryByTestId("fleet-cli-artifact-input")).toBeNull();
  expect(change()).toBeDisabled();
});

it("can retire only a proven old Windows shortcut even if the sibling cannot be measured", async () => {
  const previous = window.location.href;
  window.history.replaceState(null, "", "?cliBuild=windows&cliReadiness=windowsFileStale");
  try {
    show();
    inspect();
    expect(await screen.findByTestId("fleet-cli-execution")).toHaveTextContent("Windows could not verify");
    expect(screen.queryByTestId("fleet-cli-artifact-check")).toBeNull();
    expect(screen.queryByTestId("fleet-cli-copy")).toBeNull();
    expect(change()).toBeDisabled();
    expect(change()).toHaveTextContent("Remove shortcut");
    consent();
    fireEvent.click(change());
    expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Shortcut removed");
    expect(screen.getByTestId("fleet-cli-path")).toHaveTextContent("C:\\Preview\\app\\taomni-cli.exe");
    expect(change()).toBeDisabled();
    expect(digestRead()).toBeEnabled();
  } finally {
    window.history.replaceState(null, "", previous);
  }
});

const macCli = {
  ...measured,
  path: "/Users/qa/应用 2/Taomni.app/Contents/MacOS/taomni-cli",
  compatibility: { ...cliRelease, os: "macos", agentLlm: false },
};

it.each(["aarch64", "x86_64"])("compares the matching macOS %s receipt and never reuses a moved app", async (architecture) => {
  show();
  const selected = { ...macCli, compatibility: { ...macCli.compatibility, architecture } };
  invoke.mockResolvedValueOnce({ ...selected, artifact: undefined });
  inspect();
  expect(await screen.findByTestId("fleet-cli-artifact-help")).toHaveTextContent("DMG");
  expect(screen.getByTestId("fleet-cli-artifact-help")).toHaveTextContent("Gatekeeper");
  expect(screen.getByTestId("fleet-cli-pair-target")).toHaveTextContent("macos · " + architecture);
  consent();
  invoke.mockClear().mockResolvedValueOnce(selected);
  digestType(fullDigest.toUpperCase());
  fireEvent.keyDown(digestInput(), { key: "Enter" });
  expect(await screen.findByTestId("fleet-cli-artifact-status")).toHaveTextContent("matches the supplied digest");
  expect(invoke.mock.calls).toEqual([["orchestration_cli", { action: "fingerprint", revision: selected.revision }]]);
  expect(change()).toBeDisabled();
  invoke.mockResolvedValueOnce({ ...selected, path: macCli.path.replace("Taomni.app", "Moved.app") });
  fireEvent.click(digestRead());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Could not measure");
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
});

it.each([
  "Taomni.app/Contents/MacOS/taomni-cli", "/Applications/.app/Contents/MacOS/taomni-cli",
  "/Applications/Taomni.app/Contents/Helpers/taomni-cli", "/Applications/taomni-cli",
  "/tmp/../Taomni.app/Contents/MacOS/taomni-cli", "/Applications//Taomni.app/Contents/MacOS/taomni-cli",
  "/Applications/Taomni.app/Contents/MacOS/taomni-cli.exe",
])("withholds the macOS receipt field outside an app sibling at %s", async (path) => {
  show();
  invoke.mockResolvedValueOnce({ ...macCli, path, artifact: undefined });
  inspect();
  await screen.findByTestId("fleet-cli-state");
  expect(screen.queryByTestId("fleet-cli-artifact-check")).toBeNull();
});

it.each(["macTemp", "macos"])("keeps temporary macOS reviews read-only and recovers a blocked app in %s", async (build) => {
  const previous = window.location.href;
  window.history.replaceState(null, "", "?cliBuild=" + build + "&cliReadiness=macFile");
  try {
    show();
    inspect();
    expect(await screen.findByTestId("fleet-cli-execution")).toHaveTextContent("macOS could not verify");
    expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
    expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
    inspect();
    const state = await screen.findByTestId("fleet-cli-state");
    expect(state).not.toHaveTextContent("AppImage");
    fireEvent.click(digestRead());
    expect(await screen.findByTestId("fleet-cli-artifact-status")).toHaveTextContent("Digest only");
    if (build === "macTemp") {
      expect(state).toHaveTextContent("Move it to Applications");
      expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
      expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
    } else {
      expect(change()).toBeDisabled();
      consent();
      expect(change()).toBeEnabled();
    }
  } finally {
    window.history.replaceState(null, "", previous);
  }
});
