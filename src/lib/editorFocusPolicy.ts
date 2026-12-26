const NON_SUPERSEDING_TRIGGERS = [
  '[data-testid="new-tab-split"]',
  '[data-testid="explorer-tab-new-notepad"]',
  '[data-testid="notepad-tool-new"]',
  '[data-testid="notepad-tool-open"]',
  '[data-testid="home-new-notepad"]',
  '[data-testid="taoffice-new-file"]',
  '[data-testid="taoffice-open-file"]',
  '[data-testid="taoffice-main-menu"]',
].join(", ");

const BLOCKING_FOCUS_CONTAINERS = [
  "dialog[open]",
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="menu"]',
  ".np-modal",
  ".np-find-bar",
].join(", ");

const TAB_RENAME_INPUTS = '[data-testid="tab-title-input"], [data-testid="explorer-tab-rename-input"]';

export function isKeyboardNavigatingTabs(doc: Document = document): boolean {
  return Boolean(doc.activeElement?.closest('[role="tablist"][data-keyboard-navigation="true"]'));
}

export function isNonSupersedingActivationFocusTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.matches('[role="tab"]') && !target.closest('[role="tablist"][data-keyboard-navigation="true"]')) {
    return true;
  }
  return Boolean(target.closest(NON_SUPERSEDING_TRIGGERS));
}

export function hasBlockingFocusOverlay(doc: Document = document): boolean {
  if (isKeyboardNavigatingTabs(doc)) return true;
  const active = doc.activeElement;
  if (active instanceof HTMLElement) {
    if (active.closest(BLOCKING_FOCUS_CONTAINERS)) return true;
    if (active.matches(TAB_RENAME_INPUTS)) return true;
  }
  return Boolean(doc.querySelector('dialog[open], [role="dialog"], [role="alertdialog"]'));
}
