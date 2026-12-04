// This script runs only inside the sandbox document. All files arrive over the instance's port.
export function connectCraft(app, init) {
  const canvas = document.getElementById(app + "_canvas");
  function connect(event) {
    if (event.source !== parent || event.data !== "taoffice-craft-connect" || event.ports.length !== 1) return;
    window.removeEventListener("message", connect);
    const port = event.ports[0];
    let file;
    let started = false;
    let serializing = false;
    function fail(error) { port.postMessage({ type: "error", message: String(error?.message ?? error) }); }
    canvas.addEventListener(app + ":ready", async () => {
      const expected = file.name;
      canvas.dispatchEvent(new CustomEvent(app + ":open", { detail: file }));
      file = null;
      // ready means that the engine accepts bytes. Wait for its active document to change.
      try {
        const until = performance.now() + 45000;
        do {
          const api = window[app];
          if (api) {
            const info = app === "wordcraft" ? await api.uiInspect() : await api.docInspect();
            const active = app === "wordcraft" ? info.documents?.find((doc) => doc.active) : info;
            if (active?.path === expected || active?.title === expected) {
              port.postMessage({ type: "opened" });
              return;
            }
          }
          await new Promise((resolve) => setTimeout(resolve, 120));
        } while (performance.now() < until);
        throw new Error("The editor could not open " + expected);
      } catch (error) { fail(error); }
    });
    canvas.addEventListener(app + ":failed", (e) => fail(e.detail.error));
    canvas.addEventListener(app + ":dirty", (e) => {
      if (e.detail.dirty) port.postMessage({ type: "edited" });
    });
    canvas.addEventListener(app + ":save", (e) => {
      const { bytes, name, export: exported } = e.detail;
      const buffer = bytes instanceof ArrayBuffer ? bytes : new Uint8Array(bytes).buffer;
      port.postMessage({ type: "copy", name, exported, bytes: buffer }, [buffer]);
    });
    port.onmessage = async ({ data }) => {
      try {
        if (data.type === "start" && !started) {
          started = true;
          file = { name: data.name, bytes: data.bytes };
          await init({ module_or_path: data.wasm });
        } else if (data.type === "save" && started && !serializing) {
          serializing = true;
          try { await window[app].execute("file.save", {}); } finally { serializing = false; }
        }
      } catch (error) { fail(error); }
    };
    port.postMessage({ type: "connected" });
  }
  window.addEventListener("message", connect);
  parent.postMessage("taoffice-craft-ready", "*");
}
