const measurementTimeout = 3000;

function beginMeasurement(frame, owner, policy, signal) {
  return new Promise((resolve) => {
    const ready = () => finish(frame.contentDocument);
    const cancel = () => finish(null);
    const timer = setTimeout(cancel, measurementTimeout);
    function finish(document) {
      frame.removeEventListener("load", ready);
      signal?.removeEventListener("abort", cancel);
      clearTimeout(timer);
      resolve(document);
    }
    frame.addEventListener("load", ready, { once: true });
    signal?.addEventListener("abort", cancel, { once: true });
    frame.srcdoc = '<html><head><meta http-equiv="Content-Security-Policy" content="' + policy
      + '"></head><body style="margin:0"></body></html>';
    owner.body.append(frame);
  });
}

function readyToMeasure(document, signal) {
  const assets = [...document.images].filter((image) => !image.complete).map((image) => image.decode());
  const fonts = document.fonts;
  if (fonts?.size) {
    // Resolve styled runs before waiting for font loads used by their line boxes.
    document.body.getBoundingClientRect();
    assets.push(fonts.ready);
  }
  if (!assets.length || signal?.aborted) return;

  return new Promise((resolve) => {
    const timer = setTimeout(finish, measurementTimeout);
    function finish() {
      clearTimeout(timer);
      signal?.removeEventListener("abort", finish);
      resolve();
    }
    signal?.addEventListener("abort", finish, { once: true });
    void Promise.allSettled(assets).then(finish);
  });
}

export async function measureWordPreview(content, policy, signal, measure) {
  const owner = content.ownerDocument;
  if (signal?.aborted || !owner.documentElement.getBoundingClientRect().width) return measure(false);

  const frame = owner.createElement("iframe");
  frame.setAttribute("sandbox", "allow-same-origin");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.style.cssText = "position:fixed; top:0; left:-3000px; width:2400px; height:1100px; border:0; opacity:0; pointer-events:none";
  try {
    const destination = await beginMeasurement(frame, owner, policy, signal);
    if (!destination?.body || signal?.aborted) return measure(false);
    destination.body.append(content);
    await readyToMeasure(destination, signal);
    return measure(!signal?.aborted);
  } finally {
    if (content.ownerDocument !== owner) owner.adoptNode(content);
    frame.remove();
  }
}
