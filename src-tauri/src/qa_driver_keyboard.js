// Embedded by the opt-in macOS QA bridge. Untrusted key events do not run
// browser editing or implicit form submission, so mirror those defaults here.
function normalizeQaWebDriverKey(value) {
  return ({
    '\uE003':'Backspace',
    '\uE004':'Tab','\uE007':'Enter','\uE008':'Shift','\uE009':'Control',
    '\uE00A':'Alt','\uE00B':'Pause','\uE00C':'Escape','\uE00D':' ',
    '\uE00E':'PageUp','\uE00F':'PageDown','\uE010':'End','\uE011':'Home',
    '\uE012':'ArrowLeft','\uE013':'ArrowUp','\uE014':'ArrowRight','\uE015':'ArrowDown',
    '\uE016':'Insert','\uE017':'Delete',
    '\uE031':'F1','\uE032':'F2','\uE033':'F3','\uE034':'F4','\uE035':'F5','\uE036':'F6',
    '\uE037':'F7','\uE038':'F8','\uE039':'F9','\uE03A':'F10','\uE03B':'F11','\uE03C':'F12',
    '\uE03D':'Meta'
  })[value] || value;
}

function moveQaInputSelection(el, key, modifiers) {
  if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) ||
      el.disabled || el.selectionStart === null || modifiers.Alt) return false;
  const start = el.selectionStart;
  const end = el.selectionEnd;
  const backward = el.selectionDirection === "backward";
  const anchor = backward ? end : start;
  const head = modifiers.Shift ? (backward ? start : end) : start;
  let target;
  if ((key === "Home" || key === "End") &&
      (modifiers.Control || modifiers.Meta || el instanceof HTMLInputElement)) {
    target = key === "Home" ? 0 : el.value.length;
  } else if (!modifiers.Control && !modifiers.Meta && key === "ArrowLeft") {
    const previous = Array.from(el.value.slice(0, head)).pop();
    target = !modifiers.Shift && start !== end ? start : head - (previous?.length || 0);
  } else if (!modifiers.Control && !modifiers.Meta && key === "ArrowRight") {
    const next = Array.from(el.value.slice(modifiers.Shift ? head : end))[0];
    target = !modifiers.Shift && start !== end ? end : head + (next?.length || 0);
  } else {
    return false;
  }
  if (modifiers.Shift) {
    el.setSelectionRange(Math.min(anchor, target), Math.max(anchor, target),
      target < anchor ? "backward" : "forward");
  } else {
    el.setSelectionRange(target, target);
  }
  return true;
}

function moveQaEditableSelection(el, key, modifiers) {
  if (!el.isContentEditable || modifiers.Alt) return false;
  const selection = el.ownerDocument.getSelection();
  if (!selection?.rangeCount || !el.contains(selection.anchorNode) || !el.contains(selection.focusNode)) return false;
  const alter = modifiers.Shift ? "extend" : "move";
  if (key === "Home" || key === "End") {
    if (modifiers.Control || modifiers.Meta) {
      // WebKit should move to the start or end of this field, not the page.
      const boundary = key === "Home" ? 0 : el.childNodes.length;
      if (modifiers.Shift) selection.extend(el, boundary);
      else selection.collapse(el, boundary);
    } else {
      selection.modify(alter, key === "Home" ? "backward" : "forward", "lineboundary");
    }
  } else if (key === "ArrowLeft" || key === "ArrowRight") {
    const left = key === "ArrowLeft";
    if (modifiers.Meta && !modifiers.Control) selection.modify(alter, left ? "backward" : "forward", "lineboundary");
    else if (!modifiers.Control && !modifiers.Meta) selection.modify(alter, left ? "left" : "right", "character");
    else return false;
  } else {
    return false;
  }
  return true;
}

function dispatchQaKeyDefault(el, key, event, modifiers) {
  if (event.defaultPrevented) return;
  // Constructed arrow events have no browser default. Preserve actual input
  // selection for subsequent typing; this is still WebView, not OS input.
  if (moveQaInputSelection(el, key, modifiers)) return;
  if (moveQaEditableSelection(el, key, modifiers)) return;
  if (modifiers.Control || modifiers.Meta || modifiers.Alt ||
      ["Control", "Shift", "Alt", "Meta"].includes(key)) return;
  if (el instanceof HTMLInputElement && el.type === "range") {
    if (el.disabled || (key !== "Home" && key !== "End")) return;
    const previous = el.value;
    const boundary = key === "Home" ? (el.min || "0") : (el.max || "100");
    // Use the host setter so React sees the same value change as a native edit.
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, boundary);
    if (el.value !== previous) {
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return;
  }
  if (el.isContentEditable) {
    if (key === "Enter") document.execCommand("insertParagraph", false, null);
    else if (key === "Backspace") document.execCommand("delete", false, null);
    else if (key === "Delete") document.execCommand("forwardDelete", false, null);
    else if (key.length === 1) document.execCommand("insertText", false, key);
    return;
  }
  if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) return;
  if (key === "Enter" && el instanceof HTMLInputElement) {
    const blockingTypes = ["text", "search", "tel", "url", "email", "password",
      "date", "month", "week", "time", "datetime-local", "number"];
    if (!blockingTypes.includes(el.type)) return;
    const form = el.form;
    if (!form) return;
    // The first associated submit button is the default, even if disabled.
    const submitter = Array.from(document.querySelectorAll("button, input")).find((control) =>
      control.form === form && (control.type === "submit" || control.type === "image"));
    if (submitter) {
      submitter.click();
    } else {
      const blockingInputs = Array.from(form.elements).filter((control) =>
        control instanceof HTMLInputElement && blockingTypes.includes(control.type));
      if (blockingInputs.length <= 1) form.requestSubmit();
    }
    return;
  }
  if (el.disabled || el.readOnly || (key.length !== 1 && key !== "Enter")) return;
  if (el instanceof HTMLInputElement && el.selectionStart === null) return;
  const start = el.selectionStart ?? el.value.length;
  const end = el.selectionEnd ?? start;
  const insert = key === "Enter" ? "\n" : key;
  el.setRangeText(insert, start, end, "end");
  el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: insert }));
}

// This QA-only default is restricted to the existing disclosure in the
// original, open browser identity dialog. Never click arbitrary summaries,
// nested controls, guest web content, system windows or the OS keyboard.
function isQaIdentityRulesDisclosure(el) {
  if (!(el instanceof HTMLElement) || el.ownerDocument !== document || !el.isConnected ||
      !el.matches("details[data-testid='browser-route-rules'] > summary") ||
      !el.closest("dialog[open][role='dialog'][aria-modal='true'][data-testid='browser-identity-dialog']") ||
      el.closest("[hidden], [inert], [aria-hidden='true'], [aria-disabled='true']")) return false;
  return el.parentElement.querySelector(":scope > summary") === el &&
    !!el.querySelector(":scope > [data-testid='browser-route-rules-label']");
}

// Default button and checkable-input activation for constructed WKWebView
// keyboard events. These are WebView actions, not physical macOS keyboard input.
function createQaButtonKeyboard() {
  let spaceTarget = null;
  return (el, type, key, event, modifiers) => {
    const unmodified = !modifiers.Control && !modifiers.Meta && !modifiers.Alt;
    const isButton = el instanceof HTMLButtonElement ||
      (el instanceof HTMLInputElement && ["button", "submit", "reset"].includes(el.type));
    const isCheckable = el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio");
    const disclosure = isQaIdentityRulesDisclosure(el);
    if (disclosure && (modifiers.Shift || event.repeat || event.isComposing || event.isTrusted)) {
      if (key === " " && !event.repeat) spaceTarget = null;
      return;
    }
    const enabled = (isButton || isCheckable || disclosure) && !el.disabled && document.activeElement === el;
    if (type === "keydown" && key === " ") {
      spaceTarget = enabled && unmodified && !event.defaultPrevented ? el : null;
    } else if (type === "keyup" && key === " ") {
      const target = spaceTarget;
      spaceTarget = null;
      if (target === el && enabled && unmodified && !event.defaultPrevented) el.click();
    } else if (type === "keydown" && key === "Enter" && (isButton || disclosure) && enabled && unmodified && !event.defaultPrevented) {
      el.click();
    }
  };
}

// A keydown may open a search field or close a dialog. Its keyup belongs to
// the element that currently owns focus, including when modifier keys follow.
function dispatchQaKeyToFocus(type, key, event, modifiers, buttonDefault) {
  const target = document.activeElement || document.body;
  target.dispatchEvent(event);
  buttonDefault(target, type, key, event, modifiers);
  if (type === "keydown") dispatchQaKeyDefault(target, key, event, modifiers);
}
