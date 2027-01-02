"use strict";

(async function compareRtc(spec) {
  const relay = spec.relay;
  const iceServers = relay ? [{urls: spec.turn, username: spec.user, credential: spec.password}]
    : [{urls: spec.stun}];
  const peer = new RTCPeerConnection({ iceServers, iceTransportPolicy: relay ? "relay" : "all" });
  const channel = peer.createDataChannel("comparison");
  const transaction = async (resource, data) => {
    const response = await fetch(p.base + resource, {
      method: "POST", cache: "no-store", body: JSON.stringify({id: spec.id, ...data})
    });
    if (!response.ok) throw new Error("Unobserved signaling");
    return response;
  };
  const selectedPair = async () => {
    // Chrome can deliver the answer before getStats publishes "succeeded".
    // Only resample the same nominated pair. Never replay signaling or data.
    let selected;
    for (let attempt = 0; attempt <= 20; attempt++) {
      const stats = await peer.getStats();
      const records = Array.from(stats.values()).filter(row =>
        row.type === "transport" && row.selectedCandidatePairId);
      if (records.length !== 1) throw new Error("Missing or ambiguous ICE transport");
      const id = records[0].selectedCandidatePairId;
      const pair = stats.get(id);
      if (!pair?.nominated || selected && selected !== id) throw new Error("Unstable ICE nomination");
      selected = id;
      const local = stats.get(pair.localCandidateId);
      const remote = stats.get(pair.remoteCandidateId);
      if (!local || !remote || remote.protocol !== "udp" || remote.address !== spec.host ||
          remote.port !== spec.port || channel.readyState !== "open") throw new Error("No selected UDP pair");
      if (pair.state === "succeeded") return { local, remote };
      if (!["in-progress", "waiting", "frozen"].includes(pair.state) || attempt === 20) break;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw new Error("ICE pair never succeeded");
  };
  const transmit = async () => {
    const { local, remote } = await selectedPair();
    await transaction("pair", {
      local: local.candidateType, remote: remote.candidateType, relayProtocol: local.relayProtocol || null
    });
    await report("rtc");
    let count = 0;
    const timer = setInterval(() => {
      if (channel.readyState !== "open" || count >= 2400) return clearInterval(timer);
      channel.send("still/" + spec.id + "/" + ++count);
    }, 250);
  };
  const failed = () => report("rtc-failure");
  channel.onopen = () => channel.send("request/" + spec.id);
  channel.onmessage = ({data}) => {
    if (data !== "answer/" + spec.id) return failed();
    transmit().catch(failed);
  };
  channel.onerror = failed;
  window.addEventListener("pagehide", () => peer.close(), { once: true });
  const gathering = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("ICE timeout")), 18000);
    peer.onicegatheringstatechange = () => {
      if (peer.iceGatheringState === "complete") {
        clearTimeout(timer);
        resolve();
      }
    };
  });
  await peer.setLocalDescription(await peer.createOffer());
  await gathering;
  const reply = await transaction("offer", {sdp: peer.localDescription.sdp});
  await peer.setRemoteDescription({ type: "answer", sdp: await reply.text() });
})(p.rtc).catch(() => report("rtc-failure"));
