// Exercise the same document script served to both Chrome and Tao Browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { Script } from "node:vm";

const { test } = process.env.VITEST
  ? await import("vitest")
  : createRequire(import.meta.url)("node:test");

const script = new Script(readFileSync(resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_compat/rtc_lab.js",
), "utf8"));
const spec = { id: "ice-relay", host: "192.0.2.8", port: 38578, relay: true };

async function run(samples, relay = true) {
  let reads = 0;
  let elapsed = 0;
  const actions = [];
  const sent = [];
  const reports = [];
  const channel = { readyState: "open", send: message => sent.push(message) };
  let finish;
  const done = new Promise(resolve => { finish = resolve; });

  class Peer {
    createDataChannel() { return channel; }
    createOffer() { return {}; }

    setLocalDescription() {
      this.localDescription = { sdp: "offer" };
      this.iceGatheringState = "complete";
      this.onicegatheringstatechange();
    }

    setRemoteDescription() {}
    getStats() {
      const row = samples[Math.min(reads++, samples.length - 1)];
      if (row.closed) channel.readyState = "closed";
      const selectedCandidatePairId = row.id ?? "pair";
      const transportId = row.transportId ?? "transport";
      const localId = row.localId ?? "local", remoteId = row.remoteId ?? "remote";
      return new Map([
        [transportId, { id: transportId, type: "transport", dtlsState: "connected", selectedCandidatePairId, ...row.transport }],
        ...(row.extra ? [["other-transport", { type: "transport", selectedCandidatePairId }]] : []),
        [selectedCandidatePairId, {
          type: "candidate-pair", nominated: true, state: "succeeded",
          transportId, localCandidateId: localId, remoteCandidateId: remoteId, ...row.pair,
        }],
        [localId, { type: "local-candidate", protocol: "udp", transportId,
          candidateType: "relay", relayProtocol: "udp", ...row.local }],
        [remoteId, { type: "remote-candidate", transportId, candidateType: "host", protocol: "udp", address: spec.host, port: spec.port, ...row.remote }],
      ]);
    }
  }

  await script.runInNewContext({
    p: { rtc: { ...spec, relay }, base: "/" }, RTCPeerConnection: Peer,
    window: { addEventListener() {} },
    fetch(path, request) {
      actions.push([path, JSON.parse(request.body)]);
      return { ok: true, text: () => "answer" };
    },
    report(event) { reports.push(event); finish(); },
    performance: { now: () => elapsed },
    setTimeout(callback, delay) {
      if (delay === 18000) return 1; // Gathering completes synchronously in this peer.
      elapsed += delay;
      if (elapsed > 5000) throw Error("Polling outlived the test budget");
      queueMicrotask(callback);
    },
    clearTimeout() {},
    setInterval() {},
  });
  channel.onopen();
  channel.onmessage({ data: "answer/" + spec.id });
  await done;
  assert.deepEqual(sent, ["request/" + spec.id]);
  assert.equal(actions.filter(([path]) => path === "/offer").length, 1);
  return { reports, pairs: actions.filter(([path]) => path === "/pair"), reads, elapsed };
}

const pending = { pair: { state: "in-progress" } };

test("waits for the same nominated pair to publish success without replaying the offer or data", async () => {
  for (const samples of [[{}], [pending, pending, pending, {}]]) {
    const result = await run(samples);
    assert.deepEqual(result.reports, ["rtc"]);
    assert.equal(result.reads, samples.length);
    assert.deepEqual(result.pairs, [["/pair", {
      id: spec.id, local: "relay", remote: "host", relayProtocol: "udp",
    }]]);
  }
});

test("never accepts stale, failed or wrong peer evidence even if a later sample looks valid", async () => {
  for (const bad of [
    { pair: { nominated: false } }, { pair: { state: "failed" } }, { closed: true },
    { extra: true }, { transportId: "new" }, { localId: "new" }, { remoteId: "new" },
    { pair: { type: "transport" } }, { pair: { transportId: "elsewhere" } },
    { transport: { dtlsState: "closed" } }, { local: { protocol: "tcp" } },
    { local: { relayProtocol: "tcp" } }, { local: { candidateType: "host" } },
    { local: { transportId: "elsewhere" } }, { remote: { transportId: "elsewhere" } },
    { remote: { type: "local-candidate" } }, { remote: { candidateType: "relay" } },
    { id: "other" }, { remote: { port: spec.port + 1 } }, { remote: { address: "192.0.2.9" } },
    { remote: { protocol: "tcp" } }, { pair: { localCandidateId: "missing" } },
  ]) {
    const result = await run([pending, bad, {}]);
    assert.deepEqual(result.reports, ["rtc-failure"]);
    assert.deepEqual(result.pairs, []);
    assert.equal(result.reads, 2);
  }
});

test("keeps the wait bounded when the selected pair never succeeds", async () => {
  const result = await run([pending]);
  assert.deepEqual(result.reports, ["rtc-failure"]);
  assert.deepEqual(result.pairs, []);
  assert.ok(result.reads > 1 && result.reads <= 32);
  assert.ok(result.elapsed >= 300 && result.elapsed <= 3000);
});

test("direct probes require a UDP candidate without a TURN allocation", async () => {
  for (const candidateType of ["host", "srflx", "prflx"]) {
    const result = await run([{ local: { candidateType, relayProtocol: undefined } }], false);
    assert.deepEqual(result.reports, ["rtc"]);
    assert.equal(result.pairs[0][1].relayProtocol, null);
  }
  for (const local of [{}, { candidateType: "host" }, { candidateType: "relay", relayProtocol: undefined }]) {
    const result = await run([{ local }], false);
    assert.deepEqual(result.reports, ["rtc-failure"]);
    assert.deepEqual(result.pairs, []);
  }
});
