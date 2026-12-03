import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { movePictureLayerEdge, pictureLayerKey } from "./presentationLayers.js";

let SlideCanvas;
let SlideThumbnailMenu;

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    ui: {
      AnchoredMenu: ({ items, testId, ariaLabel, onClose }) => <div role="menu" aria-label={ariaLabel}
        data-testid={testId} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") onClose("escape"); }}>
        {items.filter((item) => !item.separator).map((item) => <button key={item.testId} type="button"
          role={item.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
          aria-checked={item.checked} disabled={item.disabled} data-testid={item.testId}
          onClick={() => { item.onClick(); onClose("action"); }}>{item.label}</button>)}
      </div>,
    },
  });
}

beforeAll(async () => {
  stubHost();
  ({ SlideCanvas } = await import("./SlideCanvas.jsx"));
  ({ SlideThumbnailMenu } = await import("./SlideThumbnailMenu.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(stubHost);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("moves picture layers to front and back without disturbing non-target order", () => {
  expect(movePictureLayerEdge("2,5,8,9", "5", "front")).toBe("2,8,9,5");
  expect(movePictureLayerEdge("2,5,8,9", "5", "back")).toBe("5,2,8,9");
  expect(movePictureLayerEdge("2,5,8,9", "9", "front")).toBe("2,5,8,9");
  expect(movePictureLayerEdge("2,5,8,9", "2", "back")).toBe("2,5,8,9");
});

it("opens object, picture, and slide background context menus and returns focus on Escape", () => {
  const writeText = vi.fn(() => Promise.resolve());
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const edits = new Map();
  const edit = vi.fn((key, value) => edits.set(key, value));
  const actions = {
    editable: true,
    originalLayers: "2,5,8",
    canAnimate: true,
    openAnimation: vi.fn(),
    canLayout: true,
    openLayout: vi.fn(),
    canInsert: true,
    insertTextBox: vi.fn(),
    insertRectangle: vi.fn(),
    canNewSlide: true,
    newSlide: vi.fn(),
    canHide: true,
    hidden: true,
    toggleHidden: vi.fn(),
    canShow: true,
    startShow: vi.fn(),
  };
  const boxes = [
    {
      id: "2", name: "Title", move: true, resize: true, picture: false,
      frame: { x: 0, y: 0, width: 1000, height: 500 },
      paragraphs: [{ id: "p1", shapeId: "2", text: "Field review", spans: ["Field review"] }],
      paragraphStyles: new Map(),
    },
    {
      id: "5", name: "Picture 1", move: true, resize: true, picture: true,
      frame: { x: 1000, y: 0, width: 1000, height: 500 },
      paragraphs: [],
      paragraphStyles: new Map(),
    },
  ];
  const dimensions = { widthEmu: 9144000, heightEmu: 6858000 };
  render(<SlideCanvas extent={{ width: 640, height: 480 }} active boxes={boxes}
    draft={{ edits, revision: 1, edit }} path="ppt/slides/slide1.xml" dimensions={dimensions}
    busy={false} platform="linux" label={(_, en) => en} actions={actions}>
    <img data-testid="taoffice-ppt-preview" alt="Slide 1" />
  </SlideCanvas>);

  const [textBoxBtn, pictureBtn] = screen.getAllByTestId("taoffice-ppt-canvas-box");

  // Picture right-click -> Escape returns focus to picture button; Bring to Front edits layer order.
  fireEvent.contextMenu(pictureBtn, { clientX: 200, clientY: 120 });
  expect(screen.getByTestId("taoffice-ppt-canvas-menu")).toBeVisible();
  expect(screen.getByTestId("taoffice-ppt-context-bring-forward")).not.toBeDisabled();
  expect(screen.getByTestId("taoffice-ppt-context-send-backward")).not.toBeDisabled();
  fireEvent.keyDown(screen.getByTestId("taoffice-ppt-canvas-menu"), { key: "Escape" });
  expect(document.activeElement).toBe(pictureBtn);

  fireEvent.keyDown(pictureBtn, { key: "F10", shiftKey: true });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-bring-front"));
  expect(edit).toHaveBeenCalledWith(pictureLayerKey("ppt/slides/slide1.xml"), "2,8,5", "2,5,8");

  // Text box right-click -> Copy text, Animation Pane, Edit text.
  fireEvent.contextMenu(textBoxBtn, { clientX: 80, clientY: 60 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-copy-text"));
  expect(writeText).toHaveBeenCalledWith("Field review");

  fireEvent.contextMenu(textBoxBtn, { clientX: 80, clientY: 60 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-animate"));
  expect(actions.openAnimation).toHaveBeenCalledWith("2", textBoxBtn);

  fireEvent.contextMenu(textBoxBtn, { clientX: 80, clientY: 60 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-edit-text"));
  expect(screen.getByTestId("taoffice-ppt-canvas-text")).toBeVisible();
  fireEvent.keyDown(screen.getByTestId("taoffice-ppt-canvas-text"), { key: "Escape" });

  // Slide background right-click -> Layout, Insert text box, Insert rectangle, Hide checked, Show.
  const preview = screen.getByTestId("taoffice-ppt-preview");
  fireEvent.contextMenu(preview, { clientX: 400, clientY: 300 });
  expect(screen.getByTestId("taoffice-ppt-context-slide-hide")).toHaveAttribute("aria-checked", "true");
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-slide-layout"));
  expect(actions.openLayout).toHaveBeenCalledWith(screen.getByTestId("taoffice-ppt-canvas"));

  fireEvent.contextMenu(preview, { clientX: 400, clientY: 300 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-insert-textbox"));
  expect(actions.insertTextBox).toHaveBeenCalledOnce();

  fireEvent.contextMenu(preview, { clientX: 400, clientY: 300 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-slide-hide"));
  expect(actions.toggleHidden).toHaveBeenCalledOnce();

  fireEvent.contextMenu(preview, { clientX: 400, clientY: 300 });
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-slide-show"));
  expect(actions.startShow).toHaveBeenCalledWith(screen.getByTestId("taoffice-ppt-canvas"));
});

it("exposes Layout in SlideThumbnailMenu and passes the triggering thumbnail", () => {
  const trigger = document.createElement("button");
  document.body.append(trigger);
  const openLayout = vi.fn();
  render(<SlideThumbnailMenu request={{ trigger, point: { x: 20, y: 20 } }} close={() => {}}
    commands={{ change: vi.fn(), layout: "layout1", busy: false, hidden: false, toggleHidden: vi.fn(), openLayout }}
    count={2} limit={50} label={(_, en) => en} platform="linux" />);
  fireEvent.click(screen.getByTestId("taoffice-ppt-context-layout"));
  expect(openLayout).toHaveBeenCalledWith(trigger);
  trigger.remove();
});
