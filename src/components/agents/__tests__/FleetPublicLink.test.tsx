import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  availablePages, chapterDirection, decideDocument, reviewPage,
} from "../../../lib/orchestration/documentSession";
import { documentOutline, followChapter, localCapabilities } from "../../../lib/orchestration/localPlan";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-" + key);
const click = (key: string) => fireEvent.click(id(key));
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const command = "orchestration_browser_session";
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === command && args?.request?.command?.type === type).map(([, opts]) => opts.request);
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const from = "rust-borrowing";
const next = "rust-slices";
const previous = "rust-ownership";

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=public-link");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-web-page");
  expect(calls("openDocument")).toEqual([]);
  expect(calls("followDocument")).toEqual([]);
}
async function review(target = next) {
  change("link-source", from);
  change("web-page", target);
  click("web-review");
  return screen.findByTestId("fleet-link-pair");
}

it("keeps single-page and adjacent-link grants separate, without raw capability inheritance", () => {
  const settings = { publicLinks: true, maxConcurrentSlots: 2, activeSlots: 0 };
  const context = { windowLabel: "main", ptyPresets: [], acpV2Peer: null,
    capabilities: localCapabilities(["run.plan", documentOutline], "main", settings) };
  const plan: RunPlan = { projectId: "/repo", objective: "review", baseRef: "main", leadAgent: "Codex", workspaceAction: followChapter };
  expect(planScope(plan, context)).toEqual(["worktree:read", followChapter]);
  expect(planScope({ ...plan, workspaceAction: documentOutline }, context)).toBeNull();
  expect(planScope({ ...plan, allowWrite: true }, context)).toBeNull();
  expect(localCapabilities([followChapter], "main", { ...settings, publicLinks: false })).toEqual([]);
  expect(localCapabilities([followChapter], "detached", settings)).toEqual([]);
});

it("changes allowed neighbors with the starting chapter, rejects jumps and resets consent", async () => {
  await open();
  expect(id("web-page")).toBeDisabled();
  change("link-source", previous);
  expect(id("web-page")).toHaveTextContent("Next chapter");
  expect(id("web-page")).not.toHaveTextContent("The Slice Type");
  change("web-page", from);
  expect(id("web-review")).toBeEnabled();
  change("link-source", next);
  expect(id("web-page")).toHaveValue("");
  expect(id("web-review")).toBeDisabled();
  expect(id("web-page")).toHaveTextContent("Previous chapter");
  const pair = await review(previous);
  expect(pair).toHaveTextContent("Previous chapter");
  expect(pair).toHaveTextContent("ch04-02-references-and-borrowing.html");
  expect(pair).toHaveTextContent("ch04-01-what-is-ownership.html");
  expect(id("web-binding")).toHaveTextContent("At most two HTTPS requests");
  expect(id("link-source")).toBeDisabled();
  expect(id("web-discard")).toHaveFocus();
  click("web-consent");
  fireEvent.keyDown(id("web-consent"), { key: "Escape", isComposing: true });
  expect(id("web-confirm")).toBeEnabled();
  fireEvent.keyDown(id("web-consent"), { key: "Escape" });
  await screen.findByText(/Review discarded/);
  expect(id("link-source")).toHaveFocus();
  expect(id("web-page")).toBeDisabled();
  await review();
  expect(id("web-consent")).not.toBeChecked();
  expect(calls("start")).toEqual([]);
  act(() => setLocale("zh-CN"));
  expect(id("web-confirm")).toHaveTextContent("访问链接并交付一次");
});

it("approves two ordered pages with one dedicated decision and withdraws only the waiting outline", async () => {
  await open();
  click("web-route-direct");
  await review();
  expect(calls("followDocument")[0]).toEqual({ ...binding,
    command: { type: "followDocument", fromPageId: from, pageId: next, route: { mode: "direct" } } });
  expect(id("web-confirm")).toBeDisabled();
  click("web-consent");
  click("web-confirm");
  await screen.findByText(/Outline ready/);
  expect(calls("start")).toEqual([{ ...binding, command: { type: "start", confirmed: true, review: expect.any(String),
    acknowledgePublicLink: true } }]);
  expect(id("web-history")).not.toHaveTextContent("doc.rust-lang.org");
  click("web-stop");
  await screen.findByText(/Outline withdrawn/);
  expect(id("link-source")).toHaveValue("");
  expect(id("web-page")).toBeDisabled();
});

it("withdraws on Vault change without disclosing the chosen URLs", async () => {
  await open();
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-link-pair")).toBeNull();
  expect(calls("dismiss")[0].taskId).toBe("T-141");
  expect(calls("start")).toEqual([]);
});

it("refuses a wrong link relation and reopens a new choice without replay", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=public-link&staleLink=1");
  await open();
  change("link-source", from);
  change("web-page", previous);
  click("web-review");
  await screen.findByTestId("fleet-web-notice");
  expect(calls("dismiss")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-web-confirm")).toBeNull();
  click("web-refresh");
  await waitFor(() => expect(id("link-source")).toBeEnabled());
  expect(id("link-source")).toHaveValue("");
  expect(calls("start")).toEqual([]);
});

it("rejects forged origins, wrong scope, extra attributes and nonadjacent destinations", async () => {
  const { pages, route } = await availablePages(binding);
  expect(chapterDirection(pages[0], pages[1])).toBe("next");
  expect(chapterDirection(pages[2], pages[1])).toBe("prev");
  await expect(reviewPage(binding, pages[2], route, pages[0])).rejects.toThrow();
  await expect(reviewPage(binding, pages[1], route, pages[1])).rejects.toThrow();
  expect(calls("followDocument")).toHaveLength(0);
  const good = await reviewPage(binding, pages[2], route, pages[1]);
  for (const change of [{ action: documentOutline }, { link: undefined }, { page: pages[0] },
    { link: { ...good.target.link, relation: "prev" } }, { link: { ...good.target.link, href: "unrelated" } },
    { link: { ...good.target.link, page: { ...pages[1], url: "https://other.invalid/" } } }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", ...good, target: { ...good.target, ...change } });
    await expect(reviewPage(binding, pages[2], route, pages[1])).rejects.toThrow();
  }
  expect(() => decideDocument(binding, { ...good, expiresAtMs: 1 }, true)).toThrow();
  expect(calls("start")).toEqual([]);
});
