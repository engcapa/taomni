// Opt-in production protocol test over SSH. All connection details come from the runner.
const assert = require("node:assert/strict");
const { randomBytes, createHash } = require("node:crypto");
const { readFileSync } = require("node:fs");
const { once } = require("node:events");
const { setTimeout: delay } = require("node:timers/promises");
const { Client } = require("ssh2");
const { createPacer } = require("./zmodem-pacing.cjs");
const ts = require("typescript");
require.extensions[".ts"] = (mod, path) => mod._compile(ts.transpileModule(readFileSync(path,"utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText, path);
const { ZmodemSession } = require("../src/lib/zmodem.ts");
const env = process.env;
const buf = randomBytes(32 * 1024 * 1024);
const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");
const client = new Client();
const exec = (command) => new Promise((resolve, reject) => client.exec(command,
  (err, channel) => err ? reject(err) : resolve(channel)));
async function run(command) {
  const ch = await exec(command);
  let output = "";
  ch.on("data", data => { output += data; });
  const [code] = await once(ch,"close");
  assert.equal(code,0,command);
  return output.trim();
}

async function transfer(dir, upload, mode) {
  const name = mode + ".bin";
  const channel = await exec("cd " + dir + " && " + (upload ? "rz -q -y" : "sz -q success.bin"));
  const chunks = [];
  let read = 0, persisted = 0, progress = 0, complete = 0, open = 0, aborted = 0;
  let stopped = false, idle = false;
  const errors = [];
  const start = performance.now();
  const limit = 4 * 1024 * 1024;
  const pace = createPacer(limit);
  const session = new ZmodemSession(async bytes => {
    const wait = upload ? pace(bytes.length) : 0;
    if (wait) await delay(wait);
    if (!channel.destroyed && !channel.write(bytes)) await once(channel,"drain");
  }, {
    onTerminalData() {},
    onStateChange(state) { idle = state === "idle"; },
    onProgress(p) {
      assert.equal(p.bytesTransferred, upload ? read : persisted);
      assert.ok(p.bytesTransferred >= progress);
      progress = p.bytesTransferred;
      if (progress < 1024 * 1024 || mode === "success" || stopped) return;
      stopped = true;
      if (mode === "cancel") {
        session.cancel();
        setTimeout(() => channel.close(), 1500).unref();
      }
      else channel.close();
    },
    onSelectSaveDir: async () => "/fixture",
    onCheckFileExists: async () => false,
    onOpenReadStream: async () => {
      open++;
      return { handleId: "src", size: buf.length, mtime: Math.floor(Date.now()/1000) };
    },
    onReadStream: async (_,size) => {
      const chunk = buf.subarray(read,read + size);
      read += chunk.length;
      return chunk;
    },
    onCloseReadStream: async () => { open--; },
    onOpenWriteStream: async () => { open++; return "dst"; },
    onAppendWriteStream: async (_,bytes) => {
      chunks.push(bytes);
      persisted += bytes.length;
    },
    onAbortWriteStream: async () => { open--; aborted++; },
    onCloseWriteStream: async () => { open--; },
    onComplete() { complete++; },
    onError(message) { errors.push(message); },
  });
  if (upload) session.queueSend([{ name, path: name }]);
  const timer = setTimeout(() => {
    console.error("ZMODEM timeout", { upload, mode, progress, complete, idle, errors });
    channel.close();
    client.destroy();
  }, 180000);
  try {
    channel.on("data", bytes => {
      if (stopped) return;
      session.consume(bytes);
      const wait = upload ? 0 : pace(bytes.length);
      if (wait) {
        channel.pause();
        setTimeout(() => channel.resume(), wait);
      }
    });
    await once(channel, "close");
    if (mode === "interrupt") session.cancel(true);
    for (let i = 0; i < 200 && (!idle || open); i++) await delay(10);
    const seconds = (performance.now() - start)/1000;
    console.log({upload, mode, progress, open, idle, aborted, complete, seconds, errors});
    assert.equal(open,0);
    assert.ok(idle && !session.isActive);
    if (mode !== "success") {
      assert.ok(stopped && progress < buf.length && !complete);
      if (!upload) assert.equal(aborted,1);
      if (mode === "interrupt") assert.ok(errors.some(e => e.includes("interrupted")));
      return;
    }
    assert.deepEqual(errors,[]);
    assert.equal(complete,1);
    assert.equal(progress,buf.length);
    assert.ok(seconds >= buf.length / limit * 0.9);
    const digest = upload ? (await run("cd " + dir + " && sha256sum success.bin")).split(" ")[0] : sha(Buffer.concat(chunks));
    assert.equal(digest,sha(buf));
    console.log("SHA256",digest);
  } finally {
    clearTimeout(timer);
    channel.close();
  }
}

async function main() {
  assert.ok(env.ZM_KEY && env.ZM_USER && env.ZM_HOST && env.ZM_PASSWORD);
  client.connect({ host:env.ZM_HOST, port:Number(env.ZM_PORT || 22), username:env.ZM_USER,
    password:env.ZM_PASSWORD, hostHash:"sha256", hostVerifier:key => key === env.ZM_KEY });
  await once(client,"ready");
  const dir = await run("mktemp -d /tmp/taomni-zm.XXXXXXXXXX");
  assert.match(dir,/^\/tmp\/taomni-zm\.[a-zA-Z0-9]{10}$/);
  try {
    for (const mode of ["success","cancel","interrupt"]) {
      for (const upload of [true,false]) await transfer(dir, upload, mode);
    }
  } finally {
    await run("cd " + dir + " && rm -f success.bin cancel.bin interrupt.bin && rmdir " + dir);
  }
}
main().catch(err => { console.error(err); process.exitCode = 1; }).finally(() => {
  client.end();
  // Interrupted peers may leave a protocol keepalive scheduled. The client is
  // a dedicated subprocess and all stream/cleanup assertions have finished.
  setTimeout(() => process.exit(process.exitCode ?? 0), 1500).unref();
});
