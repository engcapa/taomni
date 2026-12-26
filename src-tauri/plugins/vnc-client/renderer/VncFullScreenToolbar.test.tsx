import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VNC_TOOLBAR_HIDE_MS, VNC_TOOLBAR_SHOW_MS, VncFullScreenToolbar } from "./VncFullScreenToolbar";

function renderToolbar() {
  const onCanvasPointerDown = vi.fn();
  render(
    <div data-testid="vnc-container">
      <VncFullScreenToolbar
        scaledTo100={false}
        viewOnly={false}
        maximized={false}
        fullScreen={true}
        onToggleMaximize={() => {}}
        onToggleFullScreen={() => {}}
        onToggleScale={() => {}}
        onSendCtrlAltDel={() => {}}
        onOpenMenu={() => {}}
        onEndSession={() => {}}
      />
      <canvas data-testid="vnc-canvas" onPointerDown={onCanvasPointerDown} />
    </div>,
  );
  const container = screen.getByTestId("vnc-container");
  const hotzone = screen.getByTestId("vnc-fullscreen-hotzone");
  const toolbar = screen.getByTestId("vnc-fullscreen-toolbar");
  const canvas = screen.getByTestId("vnc-canvas");
  vi.spyOn(hotzone, "getBoundingClientRect").mockReturnValue({
    left: 400,
    top: 0,
    right: 640,
    bottom: 6,
    width: 240,
    height: 6,
    x: 400,
    y: 0,
    toJSON: () => ({}),
  });
  return { container, hotzone, toolbar, canvas, onCanvasPointerDown };
}

describe("VncFullScreenToolbar", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("keeps hotzone and hidden toolbar non-blocking so top-edge remote clicks pass through", () => {
    const { hotzone, toolbar, canvas, onCanvasPointerDown } = renderToolbar();
    expect(hotzone.style.pointerEvents).toBe("none");
    expect(toolbar.style.pointerEvents).toBe("none");

    fireEvent.pointerDown(canvas, { clientX: 520, clientY: 3, button: 0, buttons: 1 });
    expect(onCanvasPointerDown).toHaveBeenCalledTimes(1);
    expect(toolbar.dataset.visible).toBe("false");
  });

  it("slides out after resting at the top-center edge and hides after leaving", () => {
    const { container, toolbar } = renderToolbar();
    expect(toolbar.dataset.visible).toBe("false");

    // Pointer resting in the top-center edge strip reveals after dwell.
    fireEvent.pointerMove(container, { clientX: 520, clientY: 2, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS - 1);
    });
    expect(toolbar.dataset.visible).toBe("false");
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(toolbar.dataset.visible).toBe("true");
    expect(toolbar.style.pointerEvents).toBe("auto");

    // Moving below the edge hides after VNC_TOOLBAR_HIDE_MS.
    fireEvent.pointerMove(container, { clientX: 520, clientY: 120, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_HIDE_MS - 1);
    });
    expect(toolbar.dataset.visible).toBe("true");
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(toolbar.dataset.visible).toBe("false");
    expect(toolbar.style.pointerEvents).toBe("none");
  });

  it("ignores brief pass-through, side top edges, and pointer drags", () => {
    const { container, toolbar } = renderToolbar();

    // Top-left and top-right edges do not trigger the centered toolbar.
    fireEvent.pointerMove(container, { clientX: 40, clientY: 2, buttons: 0 });
    fireEvent.pointerMove(container, { clientX: 980, clientY: 2, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS * 2);
    });
    expect(toolbar.dataset.visible).toBe("false");

    // Dragging across the top-center edge does not trigger the toolbar.
    fireEvent.pointerMove(container, { clientX: 520, clientY: 2, buttons: 1 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS * 2);
    });
    expect(toolbar.dataset.visible).toBe("false");

    // Passing quickly through top-center down to remote tabs does not trigger.
    fireEvent.pointerMove(container, { clientX: 520, clientY: 2, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS - 20);
    });
    fireEvent.pointerMove(container, { clientX: 520, clientY: 18, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS * 2);
    });
    expect(toolbar.dataset.visible).toBe("false");
  });

  it("stays out while hovered or pinned, and dismisses unpinned bar on canvas click", () => {
    const { container, toolbar, canvas } = renderToolbar();
    fireEvent.pointerMove(container, { clientX: 520, clientY: 2, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS);
    });
    expect(toolbar.dataset.visible).toBe("true");

    // Hovering toolbar keeps it open.
    fireEvent.pointerEnter(toolbar);
    fireEvent.pointerMove(container, { clientX: 520, clientY: 20, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_HIDE_MS * 2);
    });
    expect(toolbar.dataset.visible).toBe("true");

    // Clicking directly on canvas dismisses unpinned toolbar.
    fireEvent.pointerDown(canvas, { clientX: 100, clientY: 10, button: 0, buttons: 1 });
    expect(toolbar.dataset.visible).toBe("false");

    // Re-open and pin: stays open after leaving and after canvas click.
    fireEvent.pointerMove(container, { clientX: 520, clientY: 2, buttons: 0 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_SHOW_MS);
    });
    fireEvent.click(screen.getByTestId("vnc-fs-pin"));
    fireEvent.pointerLeave(toolbar);
    fireEvent.pointerDown(canvas, { clientX: 100, clientY: 10, button: 0, buttons: 1 });
    act(() => {
      vi.advanceTimersByTime(VNC_TOOLBAR_HIDE_MS * 2);
    });
    expect(toolbar.dataset.visible).toBe("true");
  });
});
