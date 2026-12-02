import * as React from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

vi.mock("pdfjs-dist/legacy/build/pdf.mjs", () => ({
  AnnotationMode: { ENABLE_STORAGE: 3 },
  TextLayer: class {
    constructor({ container }) {
      const text = document.createElement("span");
      text.textContent = "Quarterly report";
      container.appendChild(text);
      this.textDivs = [text];
    }
    render() { return Promise.resolve(); }
    cancel() {}
  },
}));

let PdfPage;
let PdfPageStrip;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ PdfPage } = await import("./PdfPage.jsx"));
  ({ PdfPageStrip } = await import("./PdfPageStrip.jsx"));
  vi.unstubAllGlobals();
});
afterEach(cleanup);

it("repaints form storage without recreating the text layer or moving focus", async () => {
  const cancel = vi.fn();
  const page = {
    rotate: 0,
    userUnit: 1,
    getViewport: ({ scale, rotation }) => ({ rotation, width: 420 * scale, height: 300 * scale }),
    render: vi.fn(() => ({ cancel, promise: Promise.resolve() })),
    streamTextContent: vi.fn(),
  };
  const props = { page, number: 1, sourceNumber: 1, scale: 1, rotation: 0, current: true,
    highlight: "quarterly", label: (_zh, en) => en };
  const preview = (formRevision) => <>
    <input aria-label="Contact" />
    <PdfPage {...props} formRevision={formRevision} />
  </>;
  const { rerender } = render(preview(0));
  await waitFor(() => expect(screen.getByTestId("taoffice-pdf-page")).toHaveAttribute("data-ready", "true"));
  const text = screen.getByText("Quarterly report");
  const input = screen.getByLabelText("Contact");
  input.focus();
  rerender(preview(1));
  await waitFor(() => expect(page.render).toHaveBeenCalledTimes(2));
  expect(page.render.mock.calls[1][0]).toMatchObject({ annotationMode: 3, canvas: page.render.mock.calls[0][0].canvas });
  expect(page.streamTextContent).toHaveBeenCalledOnce();
  expect(screen.getByText("Quarterly report")).toBe(text);
  expect(text).toHaveAttribute("data-search-hit");
  expect(input).toHaveFocus();
  expect(cancel).toHaveBeenCalledOnce();
});

it("keeps an editable widget on the adjacent page when its context and scale change", async () => {
  const pages = [1, 2].map((number) => ({
    rotate: 0,
    userUnit: 1,
    getViewport: ({ scale, rotation }) => ({
      scale, rotation, width: 420 * scale, height: 300 * scale,
      convertToViewportPoint: (x, y) => [x * scale, (300 - y) * scale],
    }),
    getAnnotations: vi.fn().mockResolvedValue([{
      id: String(number), rect: [36, 160, 180, 190], defaultAppearanceData: { fontSize: 12 },
    }, { id: "readonly", rect: [36, 100, 180, 130] }]),
    render: () => ({ cancel() {}, promise: Promise.resolve() }),
    streamTextContent: () => undefined,
  }));
  const fields = ["Contact", "Region"].map((name, index) => ({
    name, type: "text", value: "Original", editable: true,
    widgets: [{ id: String(index + 1), page: index, editable: true }],
  }));
  fields.push({ name: "Read only", type: "text", value: "Protected", editable: false,
    widgets: [{ id: "readonly", page: 1, editable: false }] });
  const focus = vi.fn();
  const close = vi.fn();
  const form = { fields, canEdit: true, saving: false, values: new Map(), change: vi.fn() };
  const preview = (page, scale, pageFields = { form, onFocus: focus, onClose: close }) => <PdfPageStrip
    strip={{ first: 0, width: 800, height: 800, visible: pages.map((item, index) => ({
      number: index + 1, scale, angle: 0, top: index * 300 * scale, width: 420 * scale, height: 300 * scale, model: { page: item },
    })) }}
    page={page} label={(_zh, en) => en} markup={new Map()} pageFields={pageFields} formRevision={0} />;

  const { rerender } = render(preview(1, 1));
  const region = await screen.findByRole("textbox", { name: "Region" });
  const second = screen.getAllByTestId("taoffice-pdf-page")[1];
  expect(within(second).getByRole("textbox", { name: "Region" })).toBe(region);
  expect(screen.queryByRole("textbox", { name: "Read only" })).toBeNull();
  expect(second).toHaveAttribute("data-current", "false");
  expect(region.parentElement).toHaveStyle({ fontSize: "12px", width: "144px" });
  region.focus();
  expect(focus).toHaveBeenCalledOnce();
  rerender(preview(2, 1.5));
  expect(region).toHaveFocus();
  expect(second).toHaveAttribute("data-current", "true");
  expect(region.parentElement).toHaveStyle({ fontSize: "18px", width: "216px" });
  expect(pages[1].getAnnotations).toHaveBeenCalledOnce();
  fireEvent.keyDown(region, { key: "Escape", isComposing: true });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(region, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  rerender(preview(2, 1.5, null));
  expect(screen.queryByRole("textbox", { name: "Region" })).toBeNull();
});
