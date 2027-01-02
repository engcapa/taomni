import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DeviceBar } from "./Devices";
import { DeviceAccess, type MediaState, type Track } from "./media";
import type { PagePort } from "./PageSurface";

afterEach(cleanup);

const names = "https://mic.example.org\nhttps://top.example.org";

function setup() {
  const send = vi.fn();
  const publish = vi.fn();
  const flow = new DeviceAccess(send, publish);
  flow.capabilities(7, 1);
  const status = () => publish.mock.calls.at(-1)![0] as MediaState;
  return { flow, send, status };
}

it("screens require a separate explicit selection with initial deny focus and no remembered allow", () => {
  const { flow, send, status } = setup();
  flow.request(1, 1, 8, names, true);
  const reply: PagePort["media"] = (track, action) => flow.choose(track, action, true);
  const tab = { id: 7, draft: "", media: status(), port: { media: reply } as PagePort };
  const view = render(<DeviceBar selected={tab} tabs={[tab]} t={(s) => s} />);
  expect(screen.getByTestId("bv2-media-prompt").textContent).toContain("mic.example.org");
  expect(screen.getByTestId("bv2-media-prompt").textContent).toContain("top.example.org");
  expect(document.activeElement).toBe(screen.getByTestId("bv2-media-deny"));
  expect(screen.queryByTestId("bv2-media-session")).toBeNull();
  expect(screen.queryByTestId("bv2-media-once")).toBeNull();
  const track = tab.media.tracks[0];
  reply(track, "allowSession");
  expect(send).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("bv2-media-share"));
  reply(track, "shareDesktop");
  expect(send).toHaveBeenCalledOnce();
  expect(send.mock.calls[0][0]).toEqual({ kind: "mediaDecision", request: 1, document: 1, action: "shareDesktop" });
  flow.outcome(1, 1, 1);
  expect(status().tracks[0].phase).toBe("starting");
  flow.outcome(1, 1, 2);
  tab.media = status();
  view.rerender(<DeviceBar selected={{ id: 2, draft: "" }} tabs={[tab]} t={(s) => s} />);
  expect(screen.getByTestId("bv2-media-indicator").dataset.phase).toBe("active");
  fireEvent.click(screen.getByTestId("bv2-stop-screen"));
  expect(send.mock.calls.at(-1)![0].action).toBe("revoke");
  flow.outcome(1, 1, 6);
  expect(status().tracks[0].phase).toBe("stopping");
  flow.outcome(1, 1, 3);
  expect(status().tracks).toEqual([]);
});

it("invalidates original callbacks and keeps camera and microphone results distinct", () => {
  const { flow, send, status } = setup();
  flow.request(1, 1, 1, names, true);
  const original = status().tracks[0];
  flow.capabilities(7, 0);
  flow.choose(original, "allowOnce", true);
  expect(send).not.toHaveBeenCalled();
  flow.outcome(1, 1, 4);
  flow.capabilities(7, 2);
  flow.request(2, 2, 2, names, true);
  const camera = status().tracks[0];
  expect(camera.device).toBe("camera");
  for (const track of [original, { ...camera }] as Track[]) flow.choose(track, "allowOnce", true);
  flow.choose(camera, "shareDesktop", true);
  flow.choose(camera, "allowOnce", false);
  expect(send).not.toHaveBeenCalled();
  flow.choose(camera, "allowOnce", true);
  flow.outcome(2, 2, 5);
  expect(status().issue).toBe("unavailable");
  flow.request(3, 2, 257, names, true);
  expect(send.mock.calls.at(-1)![0].action).toBe("deny");
  flow.outcome(3, 2, 0);
  flow.request(4, 2, 513, names, true);
  expect(send.mock.calls.at(-1)![0].action).toBe("allowSession");
  expect(() => flow.request(5, 2, 520, names, true)).toThrow();
});

it("denies invisible requests and rejects insecure or forged origins and duplicate responses", () => {
  const { flow, send } = setup();
  for (const text of ["http://mic.example.org\nhttps://top.example.org", "null\nnull", names + "/path", names + "\nx"]) {
    expect(() => flow.request(1, 1, 1, text, true)).toThrow();
  }
  flow.request(1, 1, 2, names, false);
  expect(send.mock.calls[0][0].action).toBe("deny");
  flow.outcome(1, 1, 0);
  expect(() => flow.outcome(1, 1, 2)).toThrow();
});

it("separates system privacy denial and portal failure from a saved site block", () => {
  const { flow, status } = setup();
  flow.request(1, 1, 2, names, true);
  expect(() => flow.outcome(1, 1, 8)).toThrow();
  flow.choose(status().tracks[0], "allowSession", true);
  flow.outcome(1, 1, 1);
  expect(() => flow.outcome(1, 1, 9)).toThrow();
  flow.outcome(1, 1, 8);
  const tab = { id: 4, draft: "", media: status() };
  const view = render(<DeviceBar selected={tab} tabs={[tab]} t={(s) => s} />);
  expect(screen.getByTestId("bv2-media-result").textContent).toContain("operating system blocked");
  expect(screen.queryByTestId("bv2-media-indicator")).toBeNull();
  expect(() => flow.outcome(1, 1, 2)).toThrow();

  flow.request(2, 1, 8, names, true);
  flow.choose(status().tracks[0], "shareDesktop", true);
  flow.outcome(2, 1, 1);
  flow.outcome(2, 1, 9);
  tab.media = status();
  view.rerender(<DeviceBar selected={tab} tabs={[tab]} t={(s) => s} />);
  expect(screen.getByTestId("bv2-media-result").textContent).toContain("PipeWire");
  expect(tab.media.tracks).toEqual([]);
});

it("keeps concurrent camera and display authorizations visible without claiming independent starts", () => {
  const { flow, status, send } = setup();
  for (const [id, bit] of [[1, 1], [2, 2], [3, 8]]) {
    flow.request(id, 1, bit, names, true);
    flow.choose(status().tracks.at(-1)!, bit === 8 ? "shareDesktop" : "allowOnce", true);
    flow.outcome(id, 1, 1);
    if (bit !== 8) flow.outcome(id, 1, 2);
  }
  expect(() => flow.outcome(1, 1, 11)).toThrow();
  flow.outcome(2, 1, 11);
  flow.outcome(3, 1, 11);
  expect(status().tracks.map(({ phase }) => phase)).toEqual(["active", "sharedVideo", "sharedVideo"]);
  const reply: PagePort["media"] = (track, action) => flow.choose(track, action, true);
  const tab = { id: 1, draft: "", media: status(), port: { media: reply } as PagePort };
  render(<DeviceBar selected={tab} tabs={[tab]} t={(s) => s} />);
  expect(screen.getAllByText("Video in use · source unconfirmed")).toHaveLength(2);
  fireEvent.click(screen.getByTestId("bv2-stop-screen"));
  expect(send.mock.calls.at(-1)?.[0]).toMatchObject({ request: 3, document: 1, action: "revoke" });
  expect(status().tracks.map(({ phase }) => phase)).toEqual(["active", "sharedVideo", "stopping"]);
  for (const id of [3, 2, 1]) flow.outcome(id, 1, 3);
  expect(status().tracks).toEqual([]);
});
