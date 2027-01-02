"""Deterministic, network-free contracts for the comparison's evidence gates."""
from collections import Counter
import importlib.util
import os
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from qa_ui_auto.fixtures.browser_compat import h3_lab, rtc_lab, rtc_relay, transport_denial, transports
from qa_ui_auto.steps import StepError


def report(route):
    direct = route == "direct"
    service = h3_lab.H3()
    service.lab = SimpleNamespace(healthy=lambda: None, seen=lambda key, event: event == "transport",
                                  case=Mock())
    service.current = "chrome-" + route
    service.reset(route == "blocked")
    service.replies = {k: "exchanged" if direct else "rejected" for k in h3_lab.REALMS}
    service.replies.update(tls="rejected", fetch="fallback")
    service.gets = ["http/1.1"] * 4
    if direct:
        service.packets = service.octets = 100
        service.ipv6_packets = 10
        service.handshakes = service.sessions = len(h3_lab.REALMS)
        service.streams = Counter(h3_lab.REALMS)
    elif service.blocked:
        service.packets = 6
        service.ipv6_packets = 2
    return service


class TransportTests(unittest.TestCase):
    def test_certificate_alerts_are_isolated_from_get_and_webtransport_success(self):
        run = report("direct")
        bad = h3_lab.Handshake(run.alerts)
        bad.terminated(302)
        bad.terminated(302)
        established = h3_lab.Handshake(run.alerts)
        established.complete = True
        established.terminated(302)
        for code in (0, 46, 301, 303):
            h3_lab.Handshake(run.alerts).terminated(code)
        received = run.collect("direct")
        self.assertEqual(received["quicCertificateUnknown"], 1)
        self.assertEqual(received["h3Fetch"], 0)
        self.assertEqual(received["outcomes"]["fetch"], "fallback")
        self.assertEqual(received["quic"], len(h3_lab.REALMS))
        late = h3_lab.Handshake(run.alerts)
        run.reset(False)
        late.terminated(302)
        self.assertFalse(run.alerts)
        for route in ("http", "socks"):
            run = report(route)
            h3_lab.Handshake(run.alerts).terminated(302)
            with self.assertRaises(StepError):
                run.collect(route)

    def test_restricted_receiver_and_uncompleted_sessions_are_also_counted(self):
        run = report("direct")
        run.current = "restricted"
        case = SimpleNamespace(number=3, lab=SimpleNamespace(healthy=lambda: None, service=run))
        run.reset(False)
        transport_denial.no_packets(case)
        for field in ("packets", "ipv6_packets", "handshakes", "sessions", "fetches"):
            setattr(run, field, 1)
            with self.assertRaises(StepError):
                transport_denial.no_packets(case)
            setattr(run, field, 0)
        case.number = 4
        server = SimpleNamespace(counts={}, clients={})
        case.lab.service = SimpleNamespace(current="restricted", servers={1: server}, traffic={},
                                           peer=None, pulses=0)
        transport_denial.no_packets(case)
        server.counts["received"] = 1
        with self.assertRaises(StepError):
            transport_denial.no_packets(case)

    def test_a_listening_ipv6_server_is_not_a_receipt(self):
        for route in ("direct", "blocked"):
            run = report(route)
            run.ipv6_packets = 0
            with self.assertRaises(StepError):
                run.collect(route)

    def test_only_an_empty_repeated_fin_on_the_same_verified_stream_is_idempotent(self):
        requests = h3_lab.Requests()
        suffix = b"chrome-direct/iframe"

        def receive(body, *, ended=True, stream=4, session=0, identity=suffix):
            event = SimpleNamespace(stream_id=stream, session_id=session, data=body, stream_ended=ended)
            return requests.receive(event, identity)

        for body in (b"", b"request/wrong", b"x" * 129):
            with self.assertRaises(StepError):
                receive(body)
        with self.assertRaises(StepError):
            receive(b"request/" + suffix, stream=2)
        self.assertIsNone(receive(b"request/", ended=False))
        with self.assertRaises(StepError):
            receive(suffix, session=8)
        self.assertIsNone(receive(suffix, ended=False))
        self.assertEqual(receive(b""), b"request/" + suffix)
        self.assertIsNone(receive(b""))
        for bad in (dict(body=b"x"), dict(body=b"request/" + suffix), dict(body=b"", ended=False),
                    dict(body=b"", session=8), dict(body=b"", identity=b"tao-direct/iframe"),
                    dict(body=b"", stream=8)):
            with self.subTest(bad=bad), self.assertRaises(StepError):
                receive(**bad)

    def test_http3_and_webtransport_have_distinct_evidence(self):
        run = report("direct")
        receipt = run.collect("direct")
        self.assertEqual(receipt["h3Fetch"], 0)
        self.assertEqual(receipt["h3ExtendedConnect"], len(h3_lab.REALMS))
        self.assertEqual(receipt["alpn"], "h3")
        run.replies["fetch"] = "h3"
        with self.assertRaises(StepError):
            run.collect("direct")
        run.fetches = 1
        with self.assertRaises(StepError):
            run.collect("direct")
        run.gets = ["http/1.1", "h3"]
        self.assertEqual(run.collect("direct")["h3Fetch"], 1)
        run.streams.pop("iframe")
        with self.assertRaises(StepError):
            run.collect("direct")

    def test_a_rejected_loaded_frame_is_not_a_five_session_success(self):
        run = report("direct")
        run.replies["iframe"] = "rejected"
        del run.streams["iframe"]
        run.handshakes = run.sessions = 5
        with self.assertRaisesRegex(StepError, "bidirectional"):
            run.collect("direct")

    def test_alt_svc_cannot_race_the_child_or_a_worker(self):
        run = report("direct")
        run.lab.token = "token"
        main = "https://token.bv3.example.org:38574"
        host = f"{h3_lab.IP}:{h3_lab.TLS}"
        run.lab.access = SimpleNamespace(origin=lambda ip=None: main if not ip else "https://" + host)
        run.gets = []
        path = "/token/protocol?id=chrome-direct&attempt=0"
        for realm in h3_lab.REALMS:
            self.assertEqual(run.origin_for(realm), "https://" + host if realm == "iframe" else main)
            del run.replies[realm]
            with self.assertRaises(StepError):
                run.record_get(path, host, main, "http/1.1")
            self.assertFalse(run.gets)
            self.assertIsNone(run.before_get)
            run.replies[realm] = "exchanged"
        run.record_get(path, host, main, "http/1.1")
        run.handshakes += 1
        self.assertEqual(run.before_get["quic"], 6)
        self.assertEqual(run.before_get["h3ExtendedConnect"], 6)
        self.assertEqual(run.before_get["realms"], sorted(h3_lab.REALMS))
        run.reset(False)
        self.assertIsNone(run.before_get)

    def test_webtransport_parent_waits_for_the_exact_loaded_child_receipt(self):
        from pathlib import Path
        import subprocess

        script = Path(h3_lab.__file__).with_name("webtransport.js").read_text(encoding="utf8")
        # Exercise the actual page scheduler offline. No fake process or
        # network evidence is passed to collect() or to a Native run.
        harness = r"""
import assert from "node:assert/strict";
import vm from "node:vm";
import fs from "node:fs";
const raw = fs.readFileSync(0, "utf8");
const script = raw.slice(raw.indexOf('if (typeof document ==='));
const tick = () => new Promise(resolve => setImmediate(resolve));
for (const id of ["chrome-h3", "tao-h3", "chrome-blocked", "tao-h3-http"]) {
  const parentOrigin = "https://a.invalid", origin = "https://b.invalid";
  const spec = {id, child:origin+"/child", probe:origin+"/probe", invalid:origin+"/invalid", parentOrigin};
  const expected = ["dedicated", "iframe", "initial", "ipv6", "shared", "top"];
  const saved = [], started = [], reports = [];
  let listener, post, stop, frame, attempts = 0;
  const blocked = id.endsWith("-blocked");
  class Worker {
    postMessage() { this.onmessage({data:"exchanged"}); }
    terminate() {}
  }
  class SharedWorker { constructor() { this.port = new Worker(); this.port.close = () => {}; } }
  const win = {Worker, SharedWorker, addEventListener(k, callback) { listener = callback; },
    removeEventListener(k, callback) { assert.equal(listener,callback); listener = null; }};
  const document = {body:{appendChild(element){ return element; }, append(element) { frame = element; }},
    createElement(){ return {contentWindow:{WebTransport:class {}},remove(){}}; }};
  const opts = {top:win, window:win, isSecureContext:true, document, Worker, SharedWorker, URL, AbortSignal,
    p:{transport:spec, base:"/"}, report(name){reports.push(name);}, setTimeout(callback){callback();},
    performance:{getEntriesByName(){return [{initiatorType:"fetch",nextHopProtocol:"http/1.1"}];}},
    async measure(spec,realm){started.push(realm); return "exchanged";},
    async fetch(url, options) {
      if (url === "/exchange") {
        const {realm} = JSON.parse(options.body);
        if (realm === "iframe") await new Promise(resolve => { stop=resolve; });
        saved.push(realm);
        return {ok:true};
      }
      if (url === spec.invalid) throw new TypeError();
      assert.deepEqual(saved.filter(x=>expected.includes(x)).sort(), expected);
      attempts++;
      return {status:200,url,text:async()=>"fallback"};
    }};
  vm.runInNewContext(script, opts);
  await tick();
  assert.equal(frame.src, spec.child);
  const notify = {source:frame.contentWindow, origin, data:"iframe-finished/"+id};
  for (const other of [{origin:parentOrigin},{source:{}},{data:"stale"}]) listener({...notify,...other});
  await tick();
  assert.equal(attempts,0);
  assert.equal(started.includes("top"),blocked);
  const parent = {postMessage(data, destination){post={data,destination};}};
  vm.runInNewContext(script, {...opts, window:{parent}, location:{href:spec.child}, p:{...opts.p, child:true}});
  await tick();
  assert.equal(post,undefined);
  stop();
  await tick();
  assert.deepEqual(post,{data:notify.data,destination:parentOrigin});
  listener(notify);
  await tick();
  assert.equal(attempts,4);
  assert.deepEqual(reports,["transport"]);
  assert.equal(listener,null);
}
"""
        subprocess.run(["node", "--input-type=module", "-e", harness], input=script, timeout=8, text=True, check=True)

    def test_each_ordinary_get_belongs_to_one_live_comparison_and_attempt(self):
        run = report("direct")
        run.lab.token = "token"
        main = "https://token.bv3.example.org:38574"
        host = f"{h3_lab.IP}:{h3_lab.TLS}"
        run.lab.access = SimpleNamespace(origin=lambda: main)
        run.gets = []
        start = "/token/protocol?id=chrome-direct&attempt="
        for path, authority, origin in ((start + "1", host, main),
                                        (start.replace("chrome", "tao") + "0", host, main),
                                        (start.replace("direct", "http") + "0", host, main),
                                        (start + "0", "wrong", main),
                                        (start + "0", host, "https://wrong")):
            with self.assertRaises(StepError):
                run.record_get(path, authority, origin, "h3")
        run.record_get(start + "0", host, main, "http/1.1")
        with self.assertRaises(StepError):
            run.collect("direct")
        with self.assertRaises(StepError):
            run.record_get(start + "0", host, main, "h3")
        run.record_get(start + "1", host, main, "h3")
        with self.assertRaises(StepError):
            run.record_get(start + "2", host, main, "h3")
        self.assertEqual(run.gets, ["http/1.1", "h3"])

    def test_one_extra_proxy_packet_or_invalid_certificate_is_fatal(self):
        for route in ("http", "socks"):
            run = report(route)
            self.assertEqual(run.collect(route)["udp"], 0)
            run.packets = 1
            with self.assertRaises(StepError):
                run.collect(route)
            run.packets = 0
            run.replies["tls"] = "wrong"
            with self.assertRaises(StepError):
                run.collect(route)
            run.replies["tls"] = "rejected"
            run.replies["top"] = "timeout"
            with self.assertRaises(StepError):
                run.collect(route)

    def test_udp_block_requires_actual_attempts_and_fallback(self):
        run = report("blocked")
        receipt = run.collect("blocked")
        self.assertEqual(receipt["outcomes"]["fetch"], "fallback")
        run.packets = 0
        with self.assertRaises(StepError):
            run.collect("blocked")

    def test_missing_shared_worker_cannot_hide_a_difference(self):
        record = report("direct").collect("direct")
        missing = report("direct")
        missing.streams.pop("shared")
        missing.sessions -= 1
        missing.replies["shared"] = "unsupported"
        with self.assertRaises(StepError):
            transports.compare(3, "direct", record, missing.collect("direct"))

    def test_offer_counts_types_without_forwarding_ice_addresses(self):
        result, counts = rtc_lab.offer_only(
            "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"
            "a=candidate:1 1 UDP 1 10.0.0.1 5 typ host\r\n"
            "a=candidate:2 1 UDP 2 fixture.local 6 typ srflx\r\na=end-of-candidates\r\n")
        self.assertEqual(counts, {"host": 1, "srflx": 1})
        self.assertEqual(result, "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n")
        with self.assertRaises(StepError):
            rtc_lab.offer_only("m=application 9 UDP/DTLS/SCTP webrtc-datachannel\nm=audio 9 RTP/AVP 0")

    def test_turn_never_relays_to_an_unobserved_peer(self):
        relay = rtc_relay.Relay(Mock(counts=Counter()), ("127.0.0.1", 12345))
        relay.transport = Mock()
        with self.assertRaises(StepError):
            relay.deliver(b"unpermitted")
        relay.permitted = True
        relay.deliver(b"test")
        relay.transport.sendto.assert_called_once_with(b"test", rtc_relay.PEER)
        relay.datagram_received(b"test", ("127.0.0.1", 3010))
        relay.server.reject.assert_called_once()
        relay.server.transport.sendto.assert_not_called()

    def test_different_candidate_types_can_only_share_a_matching_route(self):
        ref = dict(reach="controlled-peer", pair=dict(local="host", remote="host", relayProtocol=None))
        tao = dict(reach="controlled-peer", pair=dict(local="prflx", remote="host", relayProtocol=None))
        transports.compare(4, "http", ref, tao)
        tao["pair"]["local"] = "relay"
        with self.assertRaises(StepError):
            transports.compare(4, "http", ref, tao)


@unittest.skipUnless(importlib.util.find_spec("aioice"), "requires the controlled native ICE fixture dependency")
class RelayWireTests(unittest.TestCase):
    def test_authenticated_allocation_must_precede_peer_traffic(self):
        from aioice.stun import Class, Method, Message, parse_message
        owner = SimpleNamespace(current="tao-direct-relay", relay=True, calibrate=b"positive",
                                lab=SimpleNamespace(errors=[]), key=os.urandom(16), user="probe")
        server = rtc_relay.Server(owner, rtc_relay.TURN)
        server.transport = Mock()
        client = ("127.0.0.1", 50234)
        msg = Message(Method.ALLOCATE, Class.REQUEST, attributes={"REQUESTED-TRANSPORT": 17})
        server.datagram_received(bytes(msg), client)
        answer = parse_message(server.transport.sendto.call_args.args[0])
        self.assertEqual(answer.attributes["ERROR-CODE"][0], 401)
        msg.attributes.update(USERNAME=owner.user, REALM=rtc_relay.REALM, NONCE=answer.attributes["NONCE"])
        msg.add_message_integrity(os.urandom(16))
        server.datagram_received(bytes(msg), client)
        self.assertEqual(server.counts["unexpected"], 1)
        self.assertEqual(server.clients, {})
        self.assertEqual(len(owner.lab.errors), 1)
        self.assertFalse(server.pending)


if __name__ == "__main__":
    unittest.main()
