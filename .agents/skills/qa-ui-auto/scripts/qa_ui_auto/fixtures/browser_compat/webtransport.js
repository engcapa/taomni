"use strict";

async function exchange(spec, realm, Native) {
  if (typeof Native !== "function") return "unsupported";
  const suffix = spec.id + "/" + realm;
  const transport = new Native(spec.url + "/" + suffix, {
    serverCertificateHashes: [{ algorithm: "sha-256", value: new Uint8Array(spec.pin) }],
  });
  transport.closed.catch(() => {});
  try {
    await transport.ready;
    const { readable, writable } = await transport.createBidirectionalStream();
    const writer = writable.getWriter();
    await writer.write(new TextEncoder().encode("request/" + suffix));
    await writer.close();
    const reader = readable.getReader();
    let answer = "";
    for (;;) {
      const {value, done} = await reader.read();
      if (done) break;
      answer += new TextDecoder().decode(value);
      if (answer.length > 128) throw new Error("oversize");
    }
    return answer === "answer/" + suffix ? "exchanged" : "wrong";
  } catch (error) {
    return error.name === "WebTransportError" && error.source === "session" ? "rejected" : "failed";
  } finally {
    try { transport.close(); } catch { /* Already closed by the browser. */ }
  }
}

async function measure(spec, realm, Native = self.WebTransport) {
  const timeout = AbortSignal.timeout(20000);
  return Promise.race([
    exchange(spec, realm, Native),
    new Promise(resolve => timeout.addEventListener("abort", () => resolve("timeout"))),
  ]);
}

if (typeof document === "undefined") {
  const bind = (port, realm) => {
    port.onmessage = async ({ data }) => port.postMessage(await measure(data, realm));
  };
  if ("onconnect" in self) self.onconnect = e => bind(e.ports[0], "shared");
  else bind(self, "dedicated");
} else {
  const spec = p.transport;
  const save = async (realm, state) => {
    const reply = await fetch(p.base + "exchange", {
      method: "POST", body: JSON.stringify({ id: spec.id, realm, state }), cache: "no-store",
    });
    if (!reply.ok) throw new Error("unrecorded");
  };
  const worker = async shared => {
    const realm = shared ? "shared" : "dedicated";
    if (typeof (shared ? window.SharedWorker : window.Worker) !== "function") {
      return save(realm, "unsupported");
    }
    const object = shared ? new SharedWorker("transport-js") : new Worker("transport-js");
    const port = shared ? object.port : object;
    const reply = new Promise(resolve => {
      port.onmessage = event => resolve(event.data);
      object.onerror = () => resolve("failed");
      port.postMessage(spec);
    });
    await save(realm, await reply);
    if (shared) port.close();
    else object.terminate();
  };
  const protocol = async () => {
    // A different origin advertises Alt-Svc so its choice cannot be confused
    // with the extended CONNECT used by the dedicated WebTransport session.
    let negotiated = false;
    for (let i = 0; i < 4; i++) {
      const probe = spec.probe + "?id=" + spec.id + "&attempt=" + i;
      const reply = await fetch(probe, {
        cache: "no-store", redirect: "error", signal: AbortSignal.timeout(9000),
      });
      if (reply.status !== 200 || reply.url !== probe) return save("fetch", "wrong");
      const text = await reply.text();
      if (text !== "fallback" && text !== "h3") return save("fetch", "failed");
      const entries = performance.getEntriesByName(probe, "resource");
      if (entries.length !== 1 || entries[0].initiatorType !== "fetch") return save("fetch", "wrong");
      const observed = entries[0].nextHopProtocol;
      if (text === "h3" && observed === "h3") {
        negotiated = true;
        break;
      }
      if (text !== "fallback" || observed !== "http/1.1") return save("fetch", "wrong");
      await new Promise(resolve => setTimeout(resolve, 400));
    }
    return save("fetch", negotiated ? "h3" : "fallback");
  };
  const tls = async () => {
    try {
      await fetch(spec.invalid, { mode: "no-cors", signal: AbortSignal.timeout(15000) });
      await save("tls", "wrong");
    } catch (error) {
      await save("tls", error.name === "TypeError" ? "rejected" : "failed");
    }
  };
  // The loaded child lives at the same IP and port as the Alt-Svc probe.
  // Wait for its own server receipt before advertising that alternative.
  // This message is only a scheduling barrier, never evidence of success.
  const marker = "iframe-finished/" + spec.id;
  const loaded = () => new Promise(resolve => {
    const element = document.createElement("iframe");
    const origin = new URL(spec.child).origin;
    const done = event => {
      if (event.source !== element.contentWindow || event.origin !== origin || event.data !== marker) return;
      window.removeEventListener("message", done);
      resolve();
    };
    window.addEventListener("message", done);
    element.src = spec.child;
    document.body.append(element);
  });
  const run = async () => {
    if (!isSecureContext || window !== top) throw new Error("unsafe");
    // Test the synchronous initial about:blank child realm, before any
    // script can replace its native constructor, and a loaded secure child.
    const child = document.body.appendChild(document.createElement("iframe"));
    const constructor = child.contentWindow.WebTransport;
    if (typeof constructor !== "function") throw new Error("missing initial child transport");
    const synchronous = measure(spec, "initial", constructor).then(async result => {
      await save("initial", result);
      child.remove();
    });
    // Keep intentionally dropped connections on the same 20 s clock. For
    // the positive control, do not race the loaded iframe's dedicated QUIC
    // handshake against the other realms or the ordinary HTTPS fallback.
    const blocked = spec.id.endsWith("-blocked");
    if (!blocked) await synchronous;
    const iframe = loaded();
    if (!blocked) await iframe;
    await Promise.all([
      measure({ ...spec, url: spec.v6 }, "ipv6").then(result => save("ipv6", result)),
      measure(spec, "top").then(result => save("top", result)),
      synchronous, iframe, worker(false), worker(true),
    ]);
    await Promise.all([protocol(), tls()]);
    report("transport");
  };
  if (p.child) {
    if (!isSecureContext || window === top || location.href !== spec.child) throw new Error("unexpected frame");
    measure(spec, "iframe").then(result => save("iframe", result))
      .then(() => window.parent.postMessage(marker, spec.parentOrigin));
  } else {
    run().catch(() => report("wt-error"));
  }
}
