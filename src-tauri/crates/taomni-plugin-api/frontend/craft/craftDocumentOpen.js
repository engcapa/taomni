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
