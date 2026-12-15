import { forwardRef, useCallback, useLayoutEffect, useId, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { createPortal, flushSync } from "react-dom";
import { ChevronRight } from "lucide-react";
import { useFocusReturn } from "./editor/workspace/useFocusReturn";

export interface MenuItem {
  label: string;
  testId?: string;
  title?: string;
  icon?: React.ReactNode;
  shortcut?: string;
  checked?: boolean;
  role?: "menuitemradio";
  detail?: ReactNode;
  onClick?: () => void;
  danger?: boolean;
  separator?: boolean;
  sectionHeader?: boolean;
  keepOpen?: boolean;
  preventMouseDownFocus?: boolean;
  disabled?: boolean;
  disabledReason?: string;
  children?: MenuItem[];
  openOnClick?: boolean;
  customPanel?: React.ReactNode;
}

export type ContextMenuCloseReason = "escape" | "action" | "outside" | "programmatic";

export interface ContextMenuAppearance {
  appearance?: "default" | "code-candidates";
}

interface ContextMenuProps extends ContextMenuAppearance {
  items: MenuItem[];
  x: number;
  y: number;
  onClose: (reason?: ContextMenuCloseReason) => void;
  /** Root test id override (popovers that are not a bare context menu). */
  testId?: string;
  ariaLabel?: string;
  className?: string;
  autoFocus?: boolean;
  handleKeyboard?: boolean;
  closeOnTab?: boolean;
  dismissOnFocusOut?: boolean;
  anchorRef?: RefObject<HTMLElement | null>;
  id?: string;
  rovingFocus?: boolean;
}

const MENU_MARGIN = 6;

export function ContextMenu({
  items,
  x,
  y,
  onClose,
  appearance,
  testId,
  ariaLabel,
  className,
  autoFocus,
  handleKeyboard,
  closeOnTab,
  dismissOnFocusOut,
  anchorRef,
  id,
  rovingFocus,
}: ContextMenuProps) {
  // ED-PARITY-021 A3 / DEC-ALIGN-11: closing (Esc, outside click, an action
  // that moves no focus) gives focus back to the element that opened the menu.
  const ref = useRef<HTMLDivElement>(null);
  useFocusReturn(true, undefined, ref);
  const [position, setPosition] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;

    const rect = el.getBoundingClientRect();
    const window = el.ownerDocument.defaultView!;
    const maxLeft = Math.max(MENU_MARGIN, window.innerWidth - rect.width - MENU_MARGIN);
    const maxTop = Math.max(MENU_MARGIN, window.innerHeight - rect.height - MENU_MARGIN);

    setPosition({
      left: Math.min(Math.max(MENU_MARGIN, x), maxLeft),
      top: Math.min(Math.max(MENU_MARGIN, y), maxTop),
    });
  }, [x, y, items]);

  useEffect(() => {
    // A blank press in a file list calls preventDefault() on its pointerdown to
    // start rubber-band selection; the browser then never dispatches the
    // compatibility mousedown. Listen in capture phase to both events so an
    // outside press always dismisses even if a target widget calls stopPropagation.
    const document = ref.current!.ownerDocument;
    const window = document.defaultView!;
    let closed = false;
    const isInside = (target: EventTarget | null) => {
      // Adopted nodes can retain the constructor of the opener's realm.
      const node = target as Node | null;
      if (!node?.nodeType) return false;
      if (node.nodeType === 1 && (node as Element).closest("[data-taomni-context-menu]")) return true;
      return !!anchorRef?.current?.contains(node);
    };
    const handler = (e: Event) => {
      if (closed) return;
      // Submenus and custom panels render in a portal outside `ref`, so test
      // against the shared marker attribute instead of DOM containment.
      if (!isInside(e.target)) {
        closed = true;
        onClose("outside");
      }
    };
    const handleFocusIn = (e: FocusEvent) => {
      if (closed || !dismissOnFocusOut) return;
      if (!isInside(e.target)) {
        closed = true;
        onClose("outside");
      }
    };
    const handleBlur = () => {
      if (closed || !dismissOnFocusOut) return;
      closed = true;
      onClose("outside");
    };
    document.addEventListener("pointerdown", handler, true);
    document.addEventListener("mousedown", handler, true);
    if (dismissOnFocusOut) {
      document.addEventListener("focusin", handleFocusIn, true);
      window.addEventListener("blur", handleBlur);
    }
    return () => {
      document.removeEventListener("pointerdown", handler, true);
      document.removeEventListener("mousedown", handler, true);
      if (dismissOnFocusOut) {
        document.removeEventListener("focusin", handleFocusIn, true);
        window.removeEventListener("blur", handleBlur);
      }
    };
  }, [anchorRef, dismissOnFocusOut, onClose]);

  const style: CSSProperties = {
    position: "fixed",
    left: position.left,
    top: position.top,
    zIndex: "var(--taomni-z-menu-over-modal, 1100)",
  };

  return (
    <MenuSurface
      ref={ref}
      id={id}
      appearance={appearance}
      items={items}
      onClose={onClose}
      style={style}
      testId={testId}
      ariaLabel={ariaLabel}
      className={className}
      autoFocus={autoFocus ?? !rovingFocus}
      rovingFocus={rovingFocus}
      handleKeyboard={handleKeyboard}
      closeOnTab={closeOnTab}
    />
  );
}

export const MenuSurface = forwardRef<HTMLDivElement, ContextMenuAppearance & {
  items: MenuItem[];
  onClose: (reason?: ContextMenuCloseReason) => void;
  style?: CSSProperties;
  isSubmenu?: boolean;
  onBack?: () => void;
  testId?: string;
  ariaLabel?: string;
  className?: string;
  autoFocus?: boolean;
  handleKeyboard?: boolean;
  closeOnTab?: boolean;
  rovingFocus?: boolean;
  id?: string;
}>(({
  items,
  onClose,
  style,
  isSubmenu,
  onBack,
  appearance,
  testId,
  ariaLabel,
  className,
  autoFocus = true,
  handleKeyboard = true,
  closeOnTab = false,
  rovingFocus = false,
  id,
}, forwardedRef) => {
  const innerRef = useRef<HTMLDivElement | null>(null);
  const menuId = useId();

  const selectableIndices = useMemo(() => {
    return items
      .map((item, idx) => (!item.separator && !item.sectionHeader && !item.disabled ? idx : -1))
      .filter((idx) => idx !== -1);
  }, [items]);

  const [activeIndex, setActiveIndex] = useState<number>(() =>
    selectableIndices.find((index) => items[index]?.role === "menuitemradio" && items[index]?.checked)
      ?? selectableIndices[0] ?? -1);
  const [openSubmenuIndex, setOpenSubmenuIndex] = useState<number | null>(null);

  useEffect(() => {
    if (selectableIndices.length > 0 && !selectableIndices.includes(activeIndex)) {
      setActiveIndex(selectableIndices[0] ?? -1);
    }
  }, [items, selectableIndices, activeIndex]);

  const setRef = useCallback((node: HTMLDivElement | null) => {
    innerRef.current = node;
    if (typeof forwardedRef === "function") forwardedRef(node);
    else if (forwardedRef) forwardedRef.current = node;
  }, [forwardedRef]);

  // Context menus are opened from the editor (for example with Alt+Enter).
  // Move focus into the menu so navigation keys are owned by the menu rather
  // than also being interpreted by the editor as cursor movement.
  useEffect(() => {
    if (autoFocus) innerRef.current?.focus({ preventScroll: true });
  }, [autoFocus]);

  // Keyboard navigation
  useEffect(() => {
    if (!handleKeyboard) return undefined;
    const handleKeyDown = (e: KeyboardEvent) => {
      // If a submenu is currently open, let the child submenu handle the key event
      if (openSubmenuIndex !== null || e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;

      if (e.key === "ArrowDown") {
        e.preventDefault();
        e.stopPropagation();
        if (selectableIndices.length === 0) return;
        const currentPos = selectableIndices.indexOf(activeIndex);
        const nextPos = currentPos === -1 || currentPos === selectableIndices.length - 1 ? 0 : currentPos + 1;
        setActiveIndex(selectableIndices[nextPos]!);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        if (selectableIndices.length === 0) return;
        const currentPos = selectableIndices.indexOf(activeIndex);
        const prevPos = currentPos <= 0 ? selectableIndices.length - 1 : currentPos - 1;
        setActiveIndex(selectableIndices[prevPos]!);
      } else if (e.key === "Home") {
        e.preventDefault();
        e.stopPropagation();
        if (selectableIndices.length > 0) setActiveIndex(selectableIndices[0]!);
      } else if (e.key === "End") {
        e.preventDefault();
        e.stopPropagation();
        if (selectableIndices.length > 0) setActiveIndex(selectableIndices[selectableIndices.length - 1]!);
      } else if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        e.stopPropagation();
        if (activeIndex !== -1 && items[activeIndex]) {
          const item = items[activeIndex]!;
          if (item.children?.length || item.customPanel) {
            setOpenSubmenuIndex(activeIndex);
          } else if (item.onClick) {
            item.onClick();
            if (!item.keepOpen) onClose("action");
          }
        }
      } else if (e.key === "ArrowRight") {
        if (activeIndex !== -1 && items[activeIndex]) {
          const item = items[activeIndex]!;
          if (item.children?.length || item.customPanel) {
            e.preventDefault();
            e.stopPropagation();
            setOpenSubmenuIndex(activeIndex);
          }
        }
      } else if (e.key === "ArrowLeft") {
        if (isSubmenu && onBack) {
          e.preventDefault();
          e.stopPropagation();
          onBack();
        }
      } else if (e.key === "Tab" && closeOnTab && !isSubmenu) {
        e.preventDefault();
        e.stopPropagation();
        onClose("escape");
      } else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (isSubmenu && onBack) {
          onBack();
        } else {
          onClose("escape");
        }
      }
    };

    const window = innerRef.current!.ownerDocument.defaultView!;
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [activeIndex, closeOnTab, handleKeyboard, isSubmenu, items, onBack, onClose, openSubmenuIndex, selectableIndices]);

  return (
    <div
      ref={setRef}
      id={id}
      role="menu"
      aria-label={ariaLabel}
      aria-activedescendant={activeIndex >= 0 ? `${menuId}-${activeIndex}` : undefined}
      tabIndex={-1}
      data-testid={testId ?? "context-menu"}
      data-taomni-context-menu=""
      data-appearance={appearance}
      className={`min-w-[220px] ${appearance === "code-candidates" ? "py-0" : "py-1"} rounded shadow-lg border text-ui-body outline-none${className ? ` ${className}` : ""}`}
      style={{
        background: appearance === "code-candidates" ? "var(--taomni-code-tooltip-bg)" : "var(--taomni-panel-bg)",
        borderColor: appearance === "code-candidates" ? "var(--taomni-code-border)" : "var(--taomni-divider)",
        color: appearance === "code-candidates" ? "var(--taomni-code-text)" : "var(--taomni-text)",
        ...style,
        maxHeight: "calc(100vh - 12px)",
        overflowY: "auto",
      }}
    >
      {items.map((item, i) => (
        <MenuRow
          key={i}
          id={`${menuId}-${i}`}
          appearance={appearance}
          item={item}
          active={activeIndex === i}
          rovingFocus={rovingFocus}
          isSubmenuOpen={openSubmenuIndex === i}
          onHover={() => setActiveIndex(i)}
          onOpenSubmenu={() => setOpenSubmenuIndex(i)}
          onCloseSubmenu={() => setOpenSubmenuIndex((current) => current === i ? null : current)}
          onClose={onClose}
        />
      ))}
    </div>
  );
});

MenuSurface.displayName = "MenuSurface";

function PortalFlyout({
  triggerRef,
  onMouseEnter,
  onMouseLeave,
  children,
}: {
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  onMouseEnter: () => void;
  onMouseLeave: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const trigger = triggerRef.current;
    const el = ref.current;
    if (!trigger || !el) return;
    const window = trigger.ownerDocument.defaultView!;
    const tRect = trigger.getBoundingClientRect();
    const rect = el.getBoundingClientRect();

    // Prefer opening to the right of the trigger; flip left if it overflows.
    let left = tRect.right - 1;
    if (left + rect.width > window.innerWidth - MENU_MARGIN) {
      left = tRect.left - rect.width + 1;
    }
    left = Math.max(MENU_MARGIN, Math.min(left, window.innerWidth - rect.width - MENU_MARGIN));

    // Align to the trigger top; shift up if it would overflow the bottom.
    let top = tRect.top - 4;
    if (top + rect.height > window.innerHeight - MENU_MARGIN) {
      top = window.innerHeight - rect.height - MENU_MARGIN;
    }
    top = Math.max(MENU_MARGIN, top);

    setPos({ left, top });
  }, [triggerRef, children]);

  return createPortal(
    <div
      ref={ref}
      data-taomni-context-menu=""
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
      style={{
        position: "fixed",
        // Measure offscreen before the first paint while allowing menu focus.
        left: pos?.left ?? -9999,
        top: pos?.top ?? -9999,
        zIndex: "var(--taomni-z-menu-over-modal, 1100)",
      }}
    >
      {children}
    </div>,
    triggerRef.current?.closest("dialog[open]") ?? triggerRef.current?.ownerDocument.body ?? document.body,
  );
}

function MenuRow({
  id,
  appearance,
  item,
  active,
  rovingFocus,
  isSubmenuOpen,
  onHover,
  onOpenSubmenu,
  onCloseSubmenu,
  onClose,
}: {
  id: string;
  appearance?: "default" | "code-candidates";
  item: MenuItem;
  active: boolean;
  rovingFocus?: boolean;
  isSubmenuOpen: boolean;
  onHover: () => void;
  onOpenSubmenu: () => void;
  onCloseSubmenu: () => void;
  onClose: (reason?: ContextMenuCloseReason) => void;
}) {
  const triggerRef = useRef<HTMLButtonElement>(null);
  const closeTimer = useRef<number | null>(null);

  const isCodeCandidates = appearance === "code-candidates";

  const handleHover = () => {
    if (item.disabled) return;
    onHover();
  };

  const handleMouseMove = (e: React.MouseEvent) => {
    if (item.disabled) return;
    if (e.movementX !== undefined && e.movementY !== undefined && e.movementX === 0 && e.movementY === 0) {
      return;
    }
    if (!active) {
      onHover();
    }
  };

  const rowClassName = isCodeCandidates
    ? "w-full px-2 py-0.5 text-left flex items-center gap-2 disabled:opacity-40 outline-none"
    : "w-full px-3 py-1 text-left flex items-center gap-2 hover:bg-[var(--taomni-hover)] data-[active=true]:bg-[var(--taomni-hover)] disabled:opacity-40 outline-none";

  useEffect(
    () => () => {
      if (closeTimer.current != null) clearTimeout(closeTimer.current);
    },
    [],
  );

  useEffect(() => {
    if (active && triggerRef.current) {
      triggerRef.current.scrollIntoView?.({ block: "nearest" });
      if (rovingFocus) triggerRef.current.focus({ preventScroll: true });
    }
  }, [active, rovingFocus]);

  if (item.separator) {
    return <div role="separator" className="h-px mx-2 my-1" style={{ background: "var(--taomni-divider)" }} />;
  }

  if (item.sectionHeader) {
    return (
      <div data-testid={item.testId} className="px-3 py-1 text-ui-caption font-semibold uppercase text-[var(--taomni-text-muted)]">
        {item.label}
      </div>
    );
  }

  const hasChildren = !!item.children?.length || !!item.customPanel;
  const semantics = {
    id,
    role: item.role ?? (item.checked === undefined ? "menuitem" : "menuitemcheckbox"),
    "aria-checked": item.checked,
    "aria-disabled": item.disabled || undefined,
    tabIndex: -1,
    title: item.title ?? (item.disabled ? item.disabledReason : undefined),
  };
  const content = (
    <>
      <span className="w-4 flex-shrink-0 text-center">{item.checked ? "✓" : item.icon}</span>
      <span className="flex-1 truncate">{item.label}</span>
      {item.detail && <span className="shrink-0 text-ui-caption text-[var(--taomni-text-muted)]">{item.detail}</span>}
      {item.shortcut && (
        <span className="ml-6 flex-shrink-0 text-ui-small text-[var(--taomni-text-muted)]">{item.shortcut}</span>
      )}
      {hasChildren && <ChevronRight className="w-3 h-3 text-[var(--taomni-text-muted)]" />}
    </>
  );

  if (hasChildren) {
    const cancelClose = () => {
      if (closeTimer.current != null) {
        clearTimeout(closeTimer.current);
        closeTimer.current = null;
      }
    };
    const scheduleClose = () => {
      cancelClose();
      closeTimer.current = window.setTimeout(() => {
        closeTimer.current = null;
        onCloseSubmenu();
      }, 120);
    };
    const openNow = () => {
      cancelClose();
      handleHover();
      onOpenSubmenu();
    };

    return (
      <div
        className="relative group/menu-row"
        onMouseEnter={item.openOnClick ? () => { cancelClose(); handleHover(); } : (item.disabled ? undefined : openNow)}
        onMouseMove={handleMouseMove}
        onMouseLeave={scheduleClose}
      >
        <button
          {...semantics}
          aria-haspopup={item.children?.length ? "menu" : "dialog"}
          aria-expanded={isSubmenuOpen}
          ref={triggerRef}
          data-testid={item.testId ?? `context-menu-item-${slugForTestId(item.label)}`}
          data-active={active ? "true" : undefined}
          className={rowClassName}
          style={item.danger ? { color: "var(--taomni-danger-text)" } : undefined}
          disabled={item.disabled}
          onClick={item.openOnClick ? () => {
            if (isSubmenuOpen) onCloseSubmenu();
            else openNow();
          } : (item.disabled ? undefined : openNow)}
          type="button"
        >
          {content}
        </button>
        {!item.disabled && isSubmenuOpen && (
          <PortalFlyout triggerRef={triggerRef} onMouseEnter={cancelClose} onMouseLeave={scheduleClose}>
            {item.customPanel ? item.customPanel : (
              <MenuSurface
                isSubmenu
                appearance={appearance}
                items={item.children ?? []}
                onClose={onClose}
                onBack={() => {
                  cancelClose();
                  onCloseSubmenu();
                  triggerRef.current?.closest<HTMLElement>('[role="menu"]')?.focus({ preventScroll: true });
                }}
              />
            )}
          </PortalFlyout>
        )}
      </div>
    );
  }

  return (
    <button
      {...semantics}
      ref={triggerRef}
      data-testid={item.testId ?? `context-menu-item-${slugForTestId(item.label)}`}
      data-active={active ? "true" : undefined}
      className={rowClassName}
      style={item.danger ? { color: "var(--taomni-danger-text)" } : undefined}
      onMouseMove={handleMouseMove}
      onMouseDown={item.preventMouseDownFocus ? (e) => e.preventDefault() : undefined}
      onClick={() => {
        item.onClick?.();
        if (!item.keepOpen) onClose("action");
      }}
      disabled={item.disabled}
      type="button"
    >
      {content}
    </button>
  );
}

export interface UseContextMenuOptions {
  onClose?: (reason?: ContextMenuCloseReason) => void;
}

export function useContextMenu(options?: UseContextMenuOptions) {
  const [menu, setMenu] = useState<ContextMenuAppearance & { id: number; x: number; y: number; items: MenuItem[] } | null>(null);
  const nextMenuId = useRef(0);
  const onCloseRef = useRef(options?.onClose);
  onCloseRef.current = options?.onClose;
  const pendingCloseRef = useRef<ContextMenuCloseReason | null>(null);
  useLayoutEffect(() => {
    if (menu || pendingCloseRef.current === null) return;
    const reason = pendingCloseRef.current;
    pendingCloseRef.current = null;
    // Focus return must follow removal of the focused menu node. Scheduling
    // it from close() can run both its microtask and frame before React commits.
    onCloseRef.current?.(reason);
  }, [menu]);

  const show = useCallback((e: React.MouseEvent, items: MenuItem[]) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({ id: ++nextMenuId.current, x: e.clientX, y: e.clientY, items });
  }, []);
  const showAt = useCallback((x: number, y: number, items: MenuItem[], menuOptions?: ContextMenuAppearance) => {
    const id = ++nextMenuId.current;
    flushSync(() => setMenu({ id, x, y, items, ...menuOptions }));
  }, []);
  const refreshItems = useCallback((items: MenuItem[]) => {
    setMenu((current) => current ? { ...current, items } : current);
  }, []);

  const close = useCallback((reason?: ContextMenuCloseReason) => {
    pendingCloseRef.current = reason ?? "programmatic";
    setMenu(null);
  }, []);

  return useMemo(() => ({
    show,
    showAt,
    refreshItems,
    close,
    render: menu ? (
      <ContextMenu key={menu.id} appearance={menu.appearance} items={menu.items} x={menu.x} y={menu.y} onClose={close} />
    ) : null,
    isOpen: menu !== null,
  }), [close, menu, refreshItems, show, showAt]);
}

function slugForTestId(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "item";
}
