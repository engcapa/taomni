import { HANDOFF_TTL_MS } from "./detachedSession";

// A reload can read the connection handoff again. Never persist a command
// to upload local data with it. Only the first ready window gets the paths.
export function offerSftpUpload(paths: string[], onTimeout: () => void) {
  const name = `taomni.sftp.upload.${crypto.randomUUID()}`;
  const channel = new BroadcastChannel(name);
  const timer = setTimeout(() => {
    close();
    onTimeout();
  }, HANDOFF_TTL_MS);
  function close() {
    clearTimeout(timer);
    channel.close();
  }
  channel.onmessage = ({ data }) => {
    if (data !== "ready") return;
    channel.postMessage(paths);
    close();
  };
  return { name, close };
}

export function receiveSftpUpload(name: string, receive: (paths: string[]) => void) {
  const channel = new BroadcastChannel(name);
  const timer = setTimeout(close, HANDOFF_TTL_MS);
  function close() {
    clearTimeout(timer);
    channel.close();
  }
  channel.onmessage = ({ data }) => {
    if (!Array.isArray(data) || !data.length || !data.every((path) => typeof path === "string")) return;
    close();
    receive(data);
  };
  channel.postMessage("ready");
  return close;
}
