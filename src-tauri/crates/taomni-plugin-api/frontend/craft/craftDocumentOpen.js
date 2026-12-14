// The signed editor asks the owning window to open, create, close, or switch
// workspace documents. The sandbox supplies neither paths nor bytes.
export function connectCraftDocumentOpen(port) {
  let canOpen = false;
  let canNew = false;
  let canClose = false;
  let canSwitch = false;
  window.addEventListener("taoffice:choose-document", (event) => {
    if (!canOpen) return;
    event.preventDefault();
    port.postMessage({ type: "chooseDocument" });
  });
  // A new document gets its own workspace tab, so the editor must not replace
  // the document it already shows. Cancelling the event tells it the host owns it.
  window.addEventListener("taoffice:new-document", (event) => {
    if (!canNew) return;
    event.preventDefault();
    port.postMessage(event.detail?.template === true
      ? { type: "newDocument", template: true } : { type: "newDocument" });
  });
  window.addEventListener("taoffice:close-document", (event) => {
    if (!canClose) return;
    event.preventDefault();
    port.postMessage({ type: "closeDocument", all: event.detail?.all === true });
  });
  window.addEventListener("taoffice:switch-document", (event) => {
    if (!canSwitch || typeof event.detail?.id !== "string" || !event.detail.id) return;
    event.preventDefault();
    port.postMessage({ type: "switchDocument", id: event.detail.id });
  });
  return (value) => {
    if (typeof value === "boolean") {
      canOpen = value;
      return;
    }
    canOpen = value?.open === true;
    canNew = value?.new === true;
    canClose = value?.close === true;
    canSwitch = value?.switch === true;
  };
}

// DeckCraft uses rfd for several different file types. Only route its picture
// request to the desktop chooser. The browser and other pickers keep rfd.
export function connectCraftPicturePicker(port, canvas) {
  let serial = 0;
  let pending;
  let disposed = false;
  const settledInputs = new WeakSet();

  function hideOverlay(input) {
    const overlay = input?.closest?.("#rfd-overlay") ?? document.getElementById("rfd-overlay");
    if (overlay) {
      overlay.style.display = "none";
      overlay.setAttribute("aria-hidden", "true");
    }
  }

  function isPictureInput(input) {
    if (!input?.matches?.('#rfd-overlay input#rfd-input[type="file"]')) return false;
    const accepts = String(input.accept || "").toLowerCase().split(",").map((ext) => ext.trim());
    return accepts.includes(".png") && accepts.includes(".jpg");
  }

  function request(input) {
    if (disposed || !isPictureInput(input)) return false;
    // Always suppress rfd's web overlay and native file dialog once taken over.
    hideOverlay(input);
    if (settledInputs.has(input)) return true;
    if (pending && pending.input !== input && !pending.input.isConnected) {
      // Previous rfd input was detached externally; allow the newly mounted node.
      pending = undefined;
    }
    if (!pending) {
      pending = { input, id: ++serial };
      port.postMessage({ type: "choosePicture", id: pending.id });
    }
    return true;
  }

  function onClick(event) {
    const target = event.target;
    if (request(target)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }

  document.addEventListener("click", onClick, true);
  // WKWebView can consume transient activation before the asynchronous
  // command runs. In that case rfd mounts the dialog without clicking it.
  const observer = new MutationObserver(() => {
    if (disposed) return;
    request(document.getElementById("rfd-input"));
  });
  observer.observe(document.body, { childList: true, subtree: true });

  const reply = ({ id, file, error }) => {
    if (disposed || !pending || pending.id !== id) return;
    const { input } = pending;
    pending = undefined;
    settledInputs.add(input);
    if (input.isConnected) {
      if (file && !error) {
        const transfer = new DataTransfer();
        transfer.items.add(file);
        input.files = transfer.files;
        input.dispatchEvent(new Event("change", { bubbles: true }));
      } else {
        input.dispatchEvent(new Event("cancel", { bubbles: true }));
      }
    }
    canvas?.focus?.({ preventScroll: true });
  };

  reply.dispose = () => {
    if (disposed) return;
    disposed = true;
    observer.disconnect();
    document.removeEventListener("click", onClick, true);
    if (pending) {
      const { input } = pending;
      pending = undefined;
      settledInputs.add(input);
      if (input.isConnected) {
        input.dispatchEvent(new Event("cancel", { bubbles: true }));
      }
    }
    canvas?.focus?.({ preventScroll: true });
  };

  return reply;
}
