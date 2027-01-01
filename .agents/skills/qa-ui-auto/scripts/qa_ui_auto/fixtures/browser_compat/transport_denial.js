"use strict";

// The observer releases this request only after both the settings readback
// and the signed page's policy, process tree and private lease agree.
(async () => {
  const response = await fetch(p.base + "permit-denial", { cache: "no-store" });
  if (!response.ok || !isSecureContext) return;
  const { transport } = await response.json();
  const blocked = (scope, name) => {
    const property = Object.getOwnPropertyDescriptor(scope, name);
    return !!property && !property.configurable && !property.writable &&
      property.value === undefined && scope[name] === undefined &&
      !Reflect.defineProperty(scope, name, { value: class {} });
  };
  const rtc = (scope) => ["RTCPeerConnection", "webkitRTCPeerConnection",
    "RTCIceTransport", "RTCDtlsTransport", "RTCSctpTransport"].every(name => blocked(scope, name));
  const child = document.createElement("iframe");
  document.body.append(child);
  const initial = child.contentWindow;
  const proof = { top: rtc(window) && blocked(window, "WebTransport"), initial: rtc(initial) };
  const subframe = new Promise(resolve => { child.onload = resolve; });
  child.srcdoc = "<!doctype html><title>Secure negative control</title>";
  await subframe;
  const scope = child.contentWindow;
  proof.frame = scope.isSecureContext && rtc(scope);
  if (transport) {
    if (typeof scope.WebTransport === "undefined") {
      proof.session = "unavailable";
    } else {
      const session = new scope.WebTransport(transport.url + "/restricted/iframe", {
        serverCertificateHashes: [{ algorithm: "sha-256", value: new Uint8Array(transport.pin) }],
      });
      session.closed.catch(() => {});
      try {
        await session.ready;
        proof.session = "connected";
        session.close();
      } catch (error) {
        proof.session = error.name === "WebTransportError" && error.source === "session"
          ? "rejected" : "unexpected";
      }
    }
    // Use exactly the worker and pinned endpoint used for the positive control.
    const worker = new Worker(p.base + "transport-js");
    proof.worker = await new Promise(resolve => {
      worker.onmessage = ({ data }) => resolve(data);
      worker.postMessage(transport);
    });
    worker.terminate();
  }
  await fetch(p.base + "denial-result", {
    method: "POST", body: JSON.stringify(proof), cache: "no-store",
  });
})().catch(() => {});
