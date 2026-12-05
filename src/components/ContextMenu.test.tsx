import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ContextMenu, useContextMenu, type MenuItem } from "./ContextMenu";

afterEach(cleanup);

describe("ContextMenu", () => {
  it("starts a reopened menu with no stale flyout while refreshing preserves it", () => {
    const items: MenuItem[] = [{ label: "Appearance", children: [{ label: "Dark" }] }];
    function Harness() {
      const menu = useContextMenu();
      return <>
        <button onClick={() => menu.showAt(10, 10, items)}>Open menu</button>
        <button onClick={() => menu.refreshItems([...items])}>Refresh menu</button>
        {menu.render}
      </>;
    }
    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-appearance").parentElement!);
    expect(screen.getByTestId("context-menu-item-dark")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Refresh menu" }));
    expect(screen.getByTestId("context-menu-item-dark")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
    expect(screen.queryByTestId("context-menu-item-dark")).not.toBeInTheDocument();
    expect(screen.getByTestId("context-menu")).toHaveFocus();
  });

  it("keeps the hook controller stable across unrelated rerenders", () => {
    const controllers: Array<ReturnType<typeof useContextMenu>> = [];

    function Harness({ nonce }: { nonce: number }) {
      const contextMenu = useContextMenu();
      controllers.push(contextMenu);
      return (
        <div data-nonce={nonce}>
          <button
            type="button"
            onClick={() => contextMenu.showAt(10, 10, [{ label: "Inspect" }])}
          >
            Open menu
          </button>
          {contextMenu.render}
        </div>
      );
    }

    const rendered = render(<Harness nonce={0} />);
    const initial = controllers[controllers.length - 1];

    rendered.rerender(<Harness nonce={1} />);
    expect(controllers[controllers.length - 1]).toBe(initial);

    fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
    const opened = controllers[controllers.length - 1];
    expect(opened).not.toBe(initial);
    expect(opened.show).toBe(initial.show);
    expect(opened.showAt).toBe(initial.showAt);
    expect(opened.close).toBe(initial.close);
    expect(screen.getByTestId("context-menu-item-inspect")).toBeInTheDocument();

    rendered.rerender(<Harness nonce={2} />);
    expect(controllers[controllers.length - 1]).toBe(opened);
  });

  it("renders a flat menu and closes after a leaf click", () => {
    const onClose = vi.fn();
    const onClick = vi.fn();
    const items: MenuItem[] = [{ label: "Connect", onClick }];

    render(<ContextMenu items={items} x={10} y={10} onClose={onClose} />);

    fireEvent.click(screen.getByTestId("context-menu-item-connect"));
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it.each(["escape", "action", "outside", "programmatic"] as const)(
    "notifies %s close after the focused menu has left the DOM",
    (reason) => {
      const observations: Array<{ reason: string | undefined; menuConnected: boolean }> = [];
      function Harness() {
        const menu = useContextMenu({
          onClose: (closedReason) => observations.push({
            reason: closedReason,
            menuConnected: !!document.querySelector("[data-taomni-context-menu]"),
          }),
        });
        return <>
          <button onClick={() => menu.showAt(10, 10, [{ label: "Inspect", onClick: () => {} }])}>Open menu</button>
          <button onClick={() => menu.close()}>Close menu</button>
          {menu.render}
        </>;
      }
      render(<Harness />);
      fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
      expect(screen.getByTestId("context-menu")).toHaveFocus();
      if (reason === "escape") fireEvent.keyDown(window, { key: "Escape" });
      if (reason === "action") fireEvent.click(screen.getByTestId("context-menu-item-inspect"));
      if (reason === "outside") fireEvent.mouseDown(document.body);
      if (reason === "programmatic") fireEvent.click(screen.getByRole("button", { name: "Close menu" }));
      expect(screen.queryByTestId("context-menu")).not.toBeInTheDocument();
      expect(observations).toEqual([{ reason, menuConnected: false }]);
    },
  );

  it("opens a submenu on hover and portals its items outside the parent surface", () => {
    const onClose = vi.fn();
    const items: MenuItem[] = [
      {
        label: "Import",
        children: [
          { label: "From file", onClick: vi.fn() },
          { label: "From archive", onClick: vi.fn() },
        ],
      },
    ];

    render(<ContextMenu items={items} x={10} y={10} onClose={onClose} />);

    // Submenu is closed until the parent row is hovered.
    expect(screen.queryByTestId("context-menu-item-from-file")).not.toBeInTheDocument();

    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-import").parentElement!);

    const child = screen.getByTestId("context-menu-item-from-file");
    expect(child).toBeInTheDocument();
    // Portaled to <body>, not nested inside the triggering surface.
    const parentSurface = screen.getByTestId("context-menu-item-import").closest("[data-testid='context-menu']");
    expect(parentSurface?.contains(child)).toBe(false);
  });

  it("keeps the menu open when interacting inside a portaled submenu", () => {
    const onClose = vi.fn();
    const leafClick = vi.fn();
    const items: MenuItem[] = [
      { label: "More", children: [{ label: "Deep action", onClick: leafClick }] },
    ];

    render(<ContextMenu items={items} x={10} y={10} onClose={onClose} />);
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-more").parentElement!);

    const deep = screen.getByTestId("context-menu-item-deep-action");
    // A mousedown inside the portaled submenu must not dismiss the whole menu.
    fireEvent.mouseDown(deep);
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(deep);
    expect(leafClick).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("keeps the newly opened sibling submenu when the previous row's close timer fires", () => {
    vi.useFakeTimers();
    try {
      const items: MenuItem[] = [
        { label: "Search", children: [{ label: "Find" }] },
        { label: "View", children: [{ label: "Syntax highlighting" }] },
      ];
      render(<ContextMenu items={items} x={10} y={10} onClose={vi.fn()} />);
      const search = screen.getByRole("menuitem", { name: "Search" });
      const view = screen.getByRole("menuitem", { name: "View" });
      fireEvent.mouseEnter(search.parentElement!);
      fireEvent.mouseLeave(search.parentElement!);
      fireEvent.mouseEnter(view.parentElement!);
      expect(search).toHaveAttribute("aria-expanded", "false");
      act(() => { vi.advanceTimersByTime(120); });

      expect(view).toHaveAttribute("aria-expanded", "true");
      const submenu = screen.getByRole("menuitem", { name: "Syntax highlighting" }).closest('[role="menu"]');
      expect(submenu).toHaveFocus();
      fireEvent.keyDown(submenu!, { key: "Escape" });
      expect(view).toHaveAttribute("aria-expanded", "false");
      expect(view.closest('[role="menu"]')).toHaveFocus();
    } finally {
      vi.useRealTimers();
    }
  });

  it("focuses a visible keyboard submenu before dispatching the next key", () => {
    const focus = HTMLElement.prototype.focus;
    const focusVisible = vi.spyOn(HTMLElement.prototype, "focus").mockImplementation(function (this: HTMLElement, options) {
      if (getComputedStyle(this).visibility === "visible") focus.call(this, options);
    });
    try {
      const apply = vi.fn();
      render(<ContextMenu x={10} y={10} onClose={vi.fn()} items={[
        { label: "Style", children: [{ label: "Dashed", onClick: apply }] },
      ]} />);
      const parent = screen.getByRole("menu");
      fireEvent.keyDown(parent, { key: "ArrowRight" });
      const submenu = screen.getByRole("menuitem", { name: "Dashed" }).closest('[role="menu"]');
      expect(submenu).toHaveFocus();
      fireEvent.keyDown(submenu!, { key: "Enter" });
      expect(apply).toHaveBeenCalledTimes(1);
    } finally {
      focusVisible.mockRestore();
    }
  });

  it("closes when clicking outside any menu surface", () => {
    const onClose = vi.fn();
    render(<ContextMenu items={[{ label: "Connect", onClick: vi.fn() }]} x={10} y={10} onClose={onClose} />);

    fireEvent.mouseDown(document.body);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("closes on an outside pointerdown even when the page prevents the following mousedown", () => {
    const onClose = vi.fn();
    const onMouseDown = vi.fn();
    render(
      <>
        <div
          data-testid="file-list-blank"
          onPointerDown={(event) => event.preventDefault()}
          onMouseDown={onMouseDown}
        />
        <ContextMenu items={[{ label: "Connect", onClick: vi.fn() }]} x={10} y={10} onClose={onClose} />
      </>,
    );

    // This is the Explorer file-list blank gesture: pointerdown is cancelled, so
    // the browser never emits a mousedown and a mousedown-only listener leaks
    // the menu.
    fireEvent.pointerDown(screen.getByTestId("file-list-blank"), { button: 0 });
    expect(onMouseDown).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledWith("outside");
  });

  it("dismisses once when one outside gesture dispatches pointerdown and mousedown", () => {
    const onClose = vi.fn();
    render(<ContextMenu items={[{ label: "Connect", onClick: vi.fn() }]} x={10} y={10} onClose={onClose} />);

    fireEvent.pointerDown(document.body, { button: 0 });
    fireEvent.mouseDown(document.body, { button: 0 });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledWith("outside");
  });

  it("keeps the menu open for a pointerdown inside any menu surface", () => {
    const onClose = vi.fn();
    render(<ContextMenu items={[{ label: "Connect", onClick: vi.fn() }]} x={10} y={10} onClose={onClose} />);

    fireEvent.pointerDown(screen.getByTestId("context-menu-item-connect"));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("supports keyboard navigation with arrow keys, skips separators and disabled items, and applies with Enter", () => {
    const onClose = vi.fn();
    const onClick1 = vi.fn();
    const onClick2 = vi.fn();
    const onClick3 = vi.fn();
    const items: MenuItem[] = [
      { label: "Item 1", onClick: onClick1 },
      { separator: true, label: "sep" },
      { label: "Item 2 (Disabled)", disabled: true, onClick: onClick2 },
      { label: "Item 3", onClick: onClick3 },
    ];

    render(<ContextMenu items={items} x={10} y={10} onClose={onClose} />);

    const item1 = screen.getByTestId("context-menu-item-item-1");
    const item3 = screen.getByTestId("context-menu-item-item-3");

    // Initially first selectable item is active
    expect(item1).toHaveAttribute("data-active", "true");

    // ArrowDown skips separator and disabled item, moves to Item 3
    fireEvent.keyDown(window, { key: "ArrowDown" });
    expect(item3).toHaveAttribute("data-active", "true");
    expect(item1).not.toHaveAttribute("data-active");

    // Press Enter on Item 3
    fireEvent.keyDown(window, { key: "Enter" });
    expect(onClick3).toHaveBeenCalledTimes(1);
    expect(onClick1).not.toHaveBeenCalled();
    expect(onClick2).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("takes focus when opened so editor navigation keys are not targeted at the editor", () => {
    render(<ContextMenu items={[{ label: "Inspect" }]} x={10} y={10} onClose={vi.fn()} />);

    expect(screen.getByTestId("context-menu")).toHaveFocus();
  });

  it("closes on Escape key press", () => {
    const onClose = vi.fn();
    render(<ContextMenu items={[{ label: "Action" }]} x={10} y={10} onClose={onClose} />);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  describe("code-candidates appearance", () => {
    it("renders code candidate styling without default hover background classes", () => {
      const items: MenuItem[] = [
        { label: "Quick Fixes", disabled: true },
        { label: "Add type annotation", onClick: vi.fn() },
        { label: "Import class", onClick: vi.fn() },
      ];

      render(<ContextMenu appearance="code-candidates" items={items} x={10} y={10} onClose={vi.fn()} />);

      const menu = screen.getByTestId("context-menu");
      expect(menu).toHaveAttribute("data-appearance", "code-candidates");
      expect(menu.style.background).toBe("var(--taomni-code-tooltip-bg)");

      const header = screen.getByTestId("context-menu-item-quick-fixes");
      const fix1 = screen.getByTestId("context-menu-item-add-type-annotation");
      const fix2 = screen.getByTestId("context-menu-item-import-class");

      // Initial active index skips disabled header and selects first candidate
      expect(fix1).toHaveAttribute("data-active", "true");
      expect(fix2).not.toHaveAttribute("data-active");
      expect(header).not.toHaveAttribute("data-active");

      // Buttons under code-candidates do not have hover:bg-[var(--taomni-hover)] class
      expect(fix1.className).not.toContain("hover:bg-[var(--taomni-hover)]");
      expect(fix2.className).not.toContain("hover:bg-[var(--taomni-hover)]");
    });

    it("moves focus on arrow navigation and does not leave hover selection on previous item", () => {
      const items: MenuItem[] = [
        { label: "Fix 1", onClick: vi.fn() },
        { label: "Fix 2", onClick: vi.fn() },
      ];

      render(<ContextMenu appearance="code-candidates" items={items} x={10} y={10} onClose={vi.fn()} />);

      const fix1 = screen.getByTestId("context-menu-item-fix-1");
      const fix2 = screen.getByTestId("context-menu-item-fix-2");

      expect(fix1).toHaveAttribute("data-active", "true");
      expect(fix2).not.toHaveAttribute("data-active");

      // ArrowDown moves active to Fix 2
      fireEvent.keyDown(window, { key: "ArrowDown" });
      expect(fix2).toHaveAttribute("data-active", "true");
      expect(fix1).not.toHaveAttribute("data-active");

      // Hovering or moving mouse without physical displacement does not steal focus back
      fireEvent.mouseEnter(fix1);
      fireEvent.mouseMove(fix1, { movementX: 0, movementY: 0 });
      expect(fix2).toHaveAttribute("data-active", "true");
      expect(fix1).not.toHaveAttribute("data-active");

      // Physical mouse move on Fix 1 reactivates it
      fireEvent.mouseMove(fix1, { movementX: 2, movementY: 1 });
      expect(fix1).toHaveAttribute("data-active", "true");
      expect(fix2).not.toHaveAttribute("data-active");
    });

    it("does not activate disabled headers on mouse hover or move", () => {
      const items: MenuItem[] = [
        { label: "Header", disabled: true },
        { label: "Fix", onClick: vi.fn() },
      ];

      render(<ContextMenu appearance="code-candidates" items={items} x={10} y={10} onClose={vi.fn()} />);

      const header = screen.getByTestId("context-menu-item-header");
      const fix = screen.getByTestId("context-menu-item-fix");

      expect(fix).toHaveAttribute("data-active", "true");
      expect(header).not.toHaveAttribute("data-active");

      fireEvent.mouseEnter(header);
      expect(header).not.toHaveAttribute("data-active");
      expect(fix).toHaveAttribute("data-active", "true");

      fireEvent.mouseMove(header, { movementX: 5, movementY: 5 });
      expect(header).not.toHaveAttribute("data-active");
      expect(fix).toHaveAttribute("data-active", "true");
    });
  });
});


it("exposes the active command, checked value and unavailable state to assistive technology", () => {
  const apply = vi.fn();
  render(<ContextMenu x={20} y={20} onClose={vi.fn()} items={[
    { label: "Show details", checked: true, onClick: apply },
    { label: "Remove", disabled: true, disabledReason: "Select a file" },
    { label: "Refresh", onClick: apply },
  ]} />);
  const menu = screen.getByRole("menu");
  expect(menu).toHaveFocus();
  const checked = screen.getByRole("menuitemcheckbox", { name: /Show details/ });
  expect(checked).toHaveAttribute("aria-checked", "true");
  expect(menu).toHaveAttribute("aria-activedescendant", checked.id);
  expect(screen.getByRole("menuitem", { name: "Remove" })).toHaveAttribute("title", "Select a file");
  fireEvent.keyDown(menu, { key: "Enter", isComposing: true });
  expect(apply).not.toHaveBeenCalled();
  fireEvent.keyDown(menu, { key: "ArrowDown" });
  expect(menu).toHaveAttribute("aria-activedescendant", screen.getByRole("menuitem", { name: "Refresh" }).id);
  fireEvent.keyDown(menu, { key: "Enter" });
  expect(apply).toHaveBeenCalledTimes(1);
});

it("supports section headers, keepOpen items, preventMouseDownFocus, anchorRef toggle exclusion, and capture outside dismissal", () => {
  const onClose = vi.fn();
  const onToggle = vi.fn();
  const onApply = vi.fn();
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const anchorRef = { current: anchor };

  render(
    <>
      <div
        data-testid="stopping-widget"
        onPointerDown={(event) => event.stopPropagation()}
      />
      <ContextMenu
        x={20}
        y={20}
        anchorRef={anchorRef}
        dismissOnFocusOut
        onClose={onClose}
        items={[
          { label: "Stage", sectionHeader: true },
          { label: "Modified", testId: "filter-mod", checked: true, keepOpen: true, preventMouseDownFocus: true, onClick: onToggle },
          { label: "Apply", testId: "filter-apply", onClick: onApply },
        ]}
      />
    </>,
  );

  expect(screen.getByText("Stage")).toBeInTheDocument();
  const mod = screen.getByTestId("filter-mod");
  expect(mod).toHaveAttribute("data-active", "true");

  const md = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
  mod.dispatchEvent(md);
  expect(md.defaultPrevented).toBe(true);

  fireEvent.click(mod);
  expect(onToggle).toHaveBeenCalledTimes(1);
  expect(onClose).not.toHaveBeenCalled();

  fireEvent.keyDown(window, { key: "Enter" });
  expect(onToggle).toHaveBeenCalledTimes(2);
  expect(onClose).not.toHaveBeenCalled();

  // Clicking the trigger anchor does not prematurely fire outside close.
  fireEvent.pointerDown(anchor, { button: 0 });
  expect(onClose).not.toHaveBeenCalled();

  // Capture-phase listener catches pointerdown even when a widget stops propagation.
  fireEvent.pointerDown(screen.getByTestId("stopping-widget"), { button: 0 });
  expect(onClose).toHaveBeenCalledWith("outside");

  anchor.remove();
});
