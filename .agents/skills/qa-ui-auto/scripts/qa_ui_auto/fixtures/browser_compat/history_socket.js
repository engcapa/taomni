// Observe the browser's lifecycle. Never close, ping or reconnect a socket from the page.
(() => {
  const proof = location.pathname.split("/")[1] + "-" + task + "-$EDITION";
  const socket = new WebSocket("ws://" + location.host + location.pathname + "-stream");
  socket.onopen = () => socket.send("open-" + proof);
  socket.onmessage = event => {
    mark(event.isTrusted && event.data === "answer-" + proof ? "socket" : "failed");
  };
  let frozen = false;
  addEventListener("pagehide", event => {
    if (!event.isTrusted) return;
    frozen = event.persisted;
    if (socket.readyState === WebSocket.OPEN) {
      socket.send((frozen ? "cached-" : "leaving-") + proof);
    }
  }, {once: true});
  // This closure only exists in the first edition. A history GET cannot
  // impersonate the previous document by reporting a back_forward load.
  if (task === "journal") {
    addEventListener("pageshow", event => {
      if (event.isTrusted && event.persisted) mark(frozen ? "same" : "failed", "journal-stream");
    });
  }
})();
