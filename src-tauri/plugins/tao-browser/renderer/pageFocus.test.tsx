import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useEffect, useRef } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { PageSurface } from "./PageSurface";
import { pagePort } from "./channel";
import type { ToolStatus } from "./pageTools";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

// The installed host portals its menu outside the textarea and moves DOM
// focus to the roving menu container so keys never reach the underlying page.
function Popup({ id, items, onClose }: {
  id: string;
  items: { testId: string; onClick: () => void }[];
  onClose: (reason: string) => void;
}) {
  const menu = useRef<HTMLDivElement>(null);
  useEffect(() => { menu.current?.focus(); }, []);
  return <div id={id} ref={menu} role="menu" tabIndex={-1} onKeyDown={(event) => {
    if (event.key === "Escape") onClose("escape");
  }}>
    {items.map((item) => <button key={item.testId} data-testid={item.testId} onClick={item.onClick} />)}
  </div>;
}

function setup() {
  vi.stubGlobal("__taomniHost", { ui: { AnchoredMenu: Popup } });
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("ImageData", class {});
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    clearRect: vi.fn(), putImageData: vi.fn(),
  } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 12, 4));
  const preedit = vi.fn();
  const written: Record<string, unknown>[] = [];
  let receive!: (bytes: Uint8Array) => void;
  const port = pagePort({
    owner: { hostInstance: "h", generation: "g", identityId: "i", windowInstance: "w", surfaceId: "s", routeRevision: 1 },
    preedit,
    listen(callback) { receive = callback; return vi.fn(); },
    write(bytes) { written.push(JSON.parse(new TextDecoder().decode(bytes))); },
    dispose: vi.fn(),
  });
  const tools: ToolStatus = { devTools: true, document: 1, source: true, devices: false, open: true,
    transport: "chromeDefault", sandboxVerified: true };
  const result = vi.fn();
  render(<PageSurface active port={port} tools={tools} dispatch={port.tool} onTools={result} t={(en) => en} />);
  const field = screen.getByTestId("bv2-page-input");
  field.focus();
  let sequence = 0;
  function event(kind: number, w: number, h: number, frame: number, body: Uint8Array = new Uint8Array()) {
    const packet = new Uint8Array(28 + body.length);
    packet.set([84, 66, 1, kind]);
    const view = new DataView(packet.buffer);
    [++sequence, 1, w, h, frame].forEach((value, index) => view.setUint32(4 + index * 4, value, true));
    packet.set(body, 28);
    act(() => receive(packet));
  }
  event(6, 3, 0x10201, 1);
  const paint = (frame: number) => event(1, 12, 4, frame, new Uint8Array(12 * 4 * 4));
  paint(28);
  event(16, 0, 1, 1, Uint8Array.of(9, 0, 2, 0));
  const menu = screen.getByRole("menu");
  expect(menu).toHaveFocus();
  return { field, menu, preedit, written, paint, result };
}

it("sends the original verified inspect point before surrendering CEF focus", () => {
  const { field, preedit, written } = setup();
  expect(preedit.mock.calls).toEqual([[field], [null]]);
  fireEvent.pointerMove(field, { clientX: 8, clientY: 3, buttons: 0 });
  expect(written.map((event) => event.kind)).toEqual(["visibility", "focus", "ack"]);
  fireEvent.click(screen.getByTestId("bv2-inspect-element"));
  expect(written.slice(3)).toEqual([
    { kind: "pageTool", request: 1, document: 1, frame: 28, viewport: 1, sequence: 4,
      action: "inspectElement", x: 9, y: 2 },
    { kind: "focus", focused: false, sequence: 5, viewport: 1 },
  ]);
});

it("refuses a real intervening paint even if it has exactly the same pixels", () => {
  const { written, paint, result } = setup();
  paint(29);
  fireEvent.click(screen.getByTestId("bv2-inspect-element"));
  expect(written.some((event) => event.kind === "pageTool")).toBe(false);
  expect(result.mock.lastCall?.[0]).toMatchObject({ error: 8 });
});

it("restores preedit on escape and reports unrelated focus loss normally", () => {
  const { field, menu, preedit, written } = setup();
  fireEvent.keyDown(menu, { key: "Escape" });
  expect(field).toHaveFocus();
  expect(preedit.mock.calls).toEqual([[field], [null], [field]]);
  expect(written.filter((e) => e.kind === "focus")).toHaveLength(1);
  const other = document.createElement("button");
  document.body.append(other);
  try {
    other.focus();
    expect(written.at(-1)).toMatchObject({ kind: "focus", focused: false });
    expect(preedit).toHaveBeenLastCalledWith(null);
  } finally {
    other.remove();
  }
});
