// Ephemeral loopback SSH fixture with no shell or access to environment credentials.
const { Server, utils } = require("ssh2");
const { generateKeyPairSync, createHash, randomBytes } = require("node:crypto");
const { spawn } = require("node:child_process");
const { mkdtempSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { once } = require("node:events");

const host = "127.0.0.1";
const privateKey = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey
  .export({ type: "pkcs1", format: "pem" });
const hash = data => createHash("sha256").update(data).digest("hex");
const password = randomBytes(32).toString("hex");
const dir = mkdtempSync(join(tmpdir(), "taomni-zmodem-"));
const path = "/tmp/taomni-zm." + randomBytes(5).toString("hex");
const user = "fixture";
const server = new Server({ hostKeys: [privateKey] }, client => {
  client.on("error", error => console.error(error.message));
  client.on("authentication", auth => {
    if (auth.method === "password" && auth.username === user && auth.password === password) auth.accept();
    else auth.reject();
  });
  client.on("session", accept => {
    accept().on("exec", (accept, reject, info) => {
      const cmd = info.command;
      const output = data => {
        const ch = accept();
        ch.write(data + "\n");
        ch.exit(0);
        ch.end();
      };
      if (cmd === "mktemp -d /tmp/taomni-zm.XXXXXXXXXX") return output(path);
      if (cmd === "cd " + path + " && sha256sum success.bin") return output(hash(readFileSync(join(dir, "success.bin"))));
      if (cmd === "cd " + path + " && rm -f success.bin cancel.bin interrupt.bin && rmdir " + path) return output("");
      const upload = cmd === "cd " + path + " && rz -q -y";
      if (!upload && cmd !== "cd " + path + " && sz -q success.bin") return reject();
      const stream = accept();
      const executable = upload ? process.env.ZM_RZ || "rz" : process.env.ZM_SZ || "sz";
      const args = upload ? ["-q", "-y"] : ["-q", "success.bin"];
      const child = process.platform === "win32"
        ? spawn(executable, args, { cwd: dir, windowsHide: true })
        : spawn("python3", [join(__dirname, "zmodem-pty.py"), executable, ...args], { cwd: dir });
      stream.pipe(child.stdin);
      child.stdin.on("error", () => {});
      child.stdout.pipe(stream, { end: false });
      child.stderr.pipe(stream.stderr, { end: false });
      child.once("close", code => {
        console.log("ZMODEM peer closed", { upload, code });
        if (!stream.destroyed) { stream.exit(code ?? 1); stream.end(); }
      });
      stream.on("close", () => {
        // An interrupted SSH reader stops draining stdout. Release the pipe
        // so the PTY relay can close its master and reap the sending process.
        child.stdout.unpipe(stream);
        child.stdout.resume();
        child.stdin.end();
        const timer = setTimeout(() => { if (child.exitCode == null) child.kill(); }, 2000);
        timer.unref();
      });
    });
  });
});
async function run() {
  server.listen(0, host);
  await once(server, "listening");
  const test = spawn(process.execPath, [join(__dirname, "zmodem-live.cjs")], {
    stdio: "inherit", windowsHide: true,
    env: { ...process.env, ZM_HOST: host, ZM_PORT: String(server.address().port),
      ZM_USER: user, ZM_PASSWORD: password, ZM_KEY: hash(utils.parseKey(privateKey).getPublicSSH()) },
  });
  const watchdog = setTimeout(() => test.kill(), 600000);
  const [code] = await once(test, "exit");
  console.log("SSH client exited", code);
  clearTimeout(watchdog);
  process.exitCode = code ?? 1;
}
run().finally(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
});
