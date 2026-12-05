// The signed editor asks the owning window to choose a file. The sandbox
// supplies neither a path nor bytes and keeps editing the document it was given.
export function connectCraftDocumentOpen(port) {
  let enabled = false;
  window.addEventListener("taoffice:choose-document", (event) => {
    if (!enabled) return;
    event.preventDefault();
    port.postMessage({ type: "chooseDocument" });
  });
  return (value) => { enabled = value === true; };
}
