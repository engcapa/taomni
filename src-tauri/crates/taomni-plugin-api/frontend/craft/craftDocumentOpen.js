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
  function request(input) {
    if (!input?.matches?.('#rfd-overlay input#rfd-input[type="file"]')) return false;
    const accepts = input.accept.toLowerCase().split(",").map((ext) => ext.trim());
    if (!accepts.includes(".png") || !accepts.includes(".jpg")) return false;
    if (pending?.input !== input) {
      pending = { input, id: ++serial };
      port.postMessage({ type: "choosePicture", id: pending.id });
    }
    return true;
  }
  document.addEventListener("click", (event) => {
    if (request(event.target)) event.preventDefault();
  }, true);
  // WKWebView can consume transient activation before the asynchronous
  // command runs. In that case rfd mounts the dialog without clicking it.
  const observer = new MutationObserver(() => request(document.getElementById("rfd-input")));
  observer.observe(document.body, { childList: true });
  return ({ id, file }) => {
    if (!pending || pending.id !== id) return;
    const { input } = pending;
    pending = undefined;
    if (!input.isConnected) return;
    if (file) {
      const transfer = new DataTransfer();
      transfer.items.add(file);
      input.files = transfer.files;
    }
    input.dispatchEvent(new Event(file ? "change" : "cancel", { bubbles: true }));
    canvas.focus();
  };
}
