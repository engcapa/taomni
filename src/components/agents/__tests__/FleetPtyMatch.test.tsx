import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { CapturePage } from "../../../lib/orchestration/ptyCapture";
import type { PtyFrame } from "../../../lib/orchestration/ptyReview";
import { FleetPtyCapture } from "../FleetPtyCapture";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const locale = getLocale();
const session = { taskId: "t", dispatchId: "d", generation: "g" };
const preset = { id: "aider", name: "Aider", version: "1.0", peerRef: "a".repeat(64),
  viewport: true, captureBytes: 65536 } as const;
const common = { ...session, agentId: "pty:aider", version: preset.version, peerRef: preset.peerRef, maxInputs: 1 };
const id = (part: string) => "fleet-pty-capture-" + part;
const control = (part: string) => screen.getByTestId(id(part));
const find = (part: string) => screen.findByTestId(id(part));
const previous = () => control("previous-match");
const next = () => control("next-match");
const bytes = (s: string) => new TextEncoder().encode(s).length;
const key = "字🌍";
const fill = (s: string) => s + ".".repeat(4096 - bytes(s));
const parts = [fill(key + key), fill("skip"), key + "newer " + key + "end"];
const actions = () => invoke.mock.calls.map(([, args]) => args.request.capture);

beforeEach(() => { setLocale("en"); invoke.mockReset(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); setLocale(locale); });

function mount(chunks = parts, total = 4) {
  const text = chunks.join("");
  const tail = text.length > 16384 ? text.slice(-16384) : text;
  const frame: PtyFrame = { ...common, expiresAtMs: Date.now() + 60_000, review: "c".repeat(64),
    bytes: bytes(text) + 32, truncated: text !== tail, text: tail, status: "written", writtenCount: 1, written: true,
    hints: 0, canSend: false, canPropose: true, canAccept: false, exitCode: null, prompt: null, turnNano: null };
  let authority = true;
  const close = vi.fn();
  const matching = chunks.flatMap((s, n) => s.includes(key) ? [n] : []);
  let index = matching.length;
  let cursor = frame.review;
  const respond = (kind: string): CapturePage => {
    index += kind === "newer" ? 1 : -1;
    const at = matching[index];
    const content = chunks[at]!;
    const source = cursor;
    cursor = crypto.randomUUID();
    return { ...common, expiresAtMs: frame.expiresAtMs, bytes: frame.bytes, source, cursor, status: "capture",
      retainedBytes: bytes(text), page: index + 1, pages: matching.length, startByte: bytes(chunks.slice(0, at).join("")),
      matches: total, pageMatches: content.split(key).length - 1, truncated: false, text: content };
  };
  invoke.mockImplementation(async (_c, { request }) =>
    request.capture.kind === "close" ? {} : respond(request.capture.kind));
  render(<FleetPtyCapture target={{ ...session, preset }} frame={frame} close={close} current={() => authority} />);
  const query = control("query");
  fireEvent.change(query, { target: { value: key } });
  fireEvent.keyDown(query, { key: "Enter", isComposing: true });
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(query, { key: "Enter" });
  return { close, frame, lose: () => { authority = false; }, respond };
}

function position(current: number, local: number) {
  expect(control("position")).toHaveTextContent(`Match ${current} of 4`);
  const marks = control("text").querySelectorAll("mark");
  expect(marks).toHaveLength(2);
  expect(marks[local]).toHaveAttribute("aria-current", "true");
  expect(marks[1 - local]).not.toHaveAttribute("aria-current");
}

it("locates the newest literal and steps locally or across one rotated page without resending the query", async () => {
  const user = userEvent.setup();
  const { close } = mount();
  expect(await find("text")).toHaveFocus();
  position(4, 1);
  expect(next()).toBeDisabled();
  previous().focus();
  await user.keyboard("{Enter}");
  position(3, 0);
  expect(previous()).toHaveFocus();
  expect(actions()).toHaveLength(1);
  await user.keyboard(" ");
  await find("text");
  position(2, 1);
  expect(previous()).toHaveFocus();
  expect(actions()[1]).toEqual({ kind: "older", cursor: expect.any(String) });
  await user.keyboard("{Enter}");
  position(1, 0);
  expect(previous()).toBeDisabled();
  expect(control("text")).toHaveFocus();
  await user.click(next());
  position(2, 1);
  await user.keyboard("{Enter}");
  await find("text");
  position(3, 0);
  expect(next()).toHaveFocus();
  expect(actions().map((a) => a.kind)).toEqual(["open", "older", "newer"]);
  expect(actions()[2]).toEqual({ kind: "newer", cursor: expect.any(String) });
  expect(actions()[2].cursor).not.toEqual(actions()[1].cursor);
  await user.keyboard("{Escape}");
  expect(close).toHaveBeenCalledOnce();
  expect(actions().at(-1).kind).toBe("close");
});

it("centers the selected occurrence in the output pane without moving the task", async () => {
  mount();
  const output = await find("text");
  const first = output.querySelector("mark")!;
  output.scrollTop = 240;
  Object.defineProperty(output, "clientHeight", { value: 100 });
  vi.spyOn(output, "getBoundingClientRect").mockReturnValue({ top: 100 } as DOMRect);
  vi.spyOn(first, "getBoundingClientRect").mockReturnValue({ top: -40, height: 20 } as DOMRect);
  fireEvent.click(previous());
  expect(output.scrollTop).toBe(60);
  expect(actions()).toHaveLength(1);
  expect(first).toHaveAttribute("aria-current", "true");
});

it("keeps a UTF-8 match whole at the nominal page cut and announces its ordinal in Chinese", async () => {
  setLocale("zh-CN");
  mount([key + ".".repeat(4093 - bytes(key)), key.repeat(3)]);
  await find("text");
  expect(control("position")).toHaveTextContent("第 4 处，共 4 处");
  expect(previous()).toHaveAccessibleName("上一处匹配");
  expect(next()).toHaveAccessibleName("下一处匹配");
  fireEvent.click(control("older"));
  await find("text");
  expect(control("position")).toHaveTextContent("第 1 处，共 4 处");
  fireEvent.click(next());
  const output = await find("text");
  expect(control("position")).toHaveTextContent("第 2 处，共 4 处");
  expect(output.querySelector("mark[aria-current='true']")?.textContent).toBe(key);
  expect(control("range")).toHaveTextContent("4094");
});

it("places whole-page jumps at the adjacent edge, without inheriting a local index", async () => {
  mount();
  await find("text");
  fireEvent.click(control("older"));
  await find("text");
  position(2, 1);
  fireEvent.click(control("newer"));
  await find("text");
  position(3, 0);
});

it.each([3, 5])("rejects an impossible total of %i when all matching pages have been seen", async (total) => {
  mount([fill(key + key), fill("skip"), fill(key + key), ...Array<string>(4).fill(fill("tail"))], total);
  await find("text");
  fireEvent.click(control("older"));
  expect(await find("error")).toHaveTextContent("could not be verified");
  expect(screen.queryByTestId(id("position"))).toBeNull();
  expect(screen.queryByTestId(id("text"))).toBeNull();
});

it("refuses a local jump and a cursor move after expiry or loss of the owner", async () => {
  const { frame, lose } = mount();
  await find("text");
  const now = vi.spyOn(Date, "now").mockReturnValue(frame.expiresAtMs);
  fireEvent.click(previous());
  position(4, 1);
  now.mockRestore();
  lose();
  fireEvent.click(previous());
  fireEvent.click(control("older"));
  position(4, 1);
  expect(actions()).toHaveLength(1);
});

it("discards a match jump resolved after Escape and retires its rotated cursor", async () => {
  const { respond, close } = mount();
  await find("text");
  fireEvent.click(previous());
  let finish!: (page: CapturePage) => void;
  invoke.mockImplementationOnce(() => new Promise<CapturePage>((resolve) => { finish = resolve; }));
  fireEvent.click(previous());
  fireEvent.keyDown(control("close"), { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  const late = respond("older");
  await act(async () => { finish(late); });
  expect(actions().at(-1)).toEqual({ kind: "close", cursor: late.cursor });
  expect(screen.queryByTestId(id("position"))).toBeNull();
});
