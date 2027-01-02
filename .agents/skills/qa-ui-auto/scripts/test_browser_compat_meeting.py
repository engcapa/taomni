"""Check that a synthetic meeting cannot pass with only a local preview."""
import asyncio
import struct
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import conference, conference_relay
from qa_ui_auto.steps import StepError


class PeerEvidenceTest(unittest.TestCase):
    def test_a_decoded_call_alone_does_not_identify_a_direct_connection(self):
        from pathlib import Path
        import subprocess

        page = Path(conference.__file__).with_suffix(".html").read_text(encoding="utf-8")
        pair = page[page.index("function directPair("):page.index("function syntheticPair(")]
        script = r"""
import assert from "node:assert/strict";
const transport = {type:"transport", selectedCandidatePairId:"pair", dtlsState:"connected"};
const pair = {type:"candidate-pair", nominated:true, state:"succeeded",
  localCandidateId:"a", remoteCandidateId:"b"};
const local = {type:"local-candidate", protocol:"udp", candidateType:"host"};
const remote = {type:"remote-candidate", protocol:"udp", candidateType:"prflx"};
const stats = new Map([["transport",transport],["pair",pair],["a",local],["b",remote]]);
assert.equal(directPair(stats), true);
for (const [row,key,value] of [
  [transport,"selectedCandidatePairId","unknown"], [transport,"dtlsState","connecting"],
  [pair,"nominated",false], [pair,"state","in-progress"], [pair,"localCandidateId","b"],
  [local,"candidateType","relay"], [remote,"candidateType","relay"],
  [local,"relayProtocol","udp"], [remote,"protocol","tcp"], [local,"protocol","tcp"],
]) {
  const original = row[key];
  row[key] = value;
  assert.equal(directPair(stats), false);
  row[key] = original;
}
stats.set("second", transport);
assert.equal(directPair(stats), false);
stats.delete("second");
assert.equal(selectedPair(stats, true), false);
local.candidateType = "relay";
local.relayProtocol = "udp";
assert.equal(selectedPair(stats, true), false);
remote.candidateType = "relay";
assert.equal(selectedPair(stats, true), true);
assert.equal(directPair(stats), false);
local.relayProtocol = "tcp";
assert.equal(selectedPair(stats, true), false);
"""
        subprocess.run(["node", "--input-type=module", "-"], text=True, timeout=8, check=True,
                       input=pair + script)

    def test_each_checkpoint_requires_received_and_sent_media_and_actual_decode(self):
        for position, phase in enumerate(conference.EVENTS):
            valid = dict(conference.COUNTS)
            conference.validate(phase, valid, position)
            for key, amount in valid.items():
                for value in [0, True, amount - 1, 100_000_001, "positive"]:
                    with self.subTest(key=key, phase=phase, value=value), self.assertRaises(StepError):
                        conference.validate(phase, {**valid, key: value}, position)
            with self.assertRaises(StepError):
                conference.validate(phase, {**valid, "sdp": "not permitted"}, position)
            with self.assertRaises(StepError):
                conference.validate(phase, valid, position + 1)

    def test_failed_meeting_cannot_report_track_details_or_count_as_success(self):
        for invalid in ({}, {"step": "capture", "sdp": "private"}, {"step": "unexpected"}):
            with self.assertRaises(StepError):
                conference.failure_step(invalid)
        case = SimpleNamespace(lab=Mock(), meeting_failure=conference.failure_step({"step": "capture"}))
        with self.assertRaisesRegex(StepError, "failed during capture"):
            conference.run(case, None, "peers-live")

    def test_display_metadata_and_sender_identity_are_not_interchangeable_with_a_camera(self):
        # Exercise the actual predicates served to Chromium. No device, SDP,
        # DOM, or external network is involved in this negative contract.
        from pathlib import Path
        import subprocess

        fixtures = Path(conference.__file__).parent
        meeting = (fixtures / "conference.html").read_text(encoding="utf-8")
        devices = (fixtures / "document.html").read_text(encoding="utf-8")
        inputs = devices[devices.index("function testInput("):devices.index("function desktopSource(track)")]
        direct = devices[devices.index("function desktopSource(track)"):devices.index("async function presentedDesktop")]
        predicates = meeting[meeting.index("function syntheticPair("):meeting.index("async function receiving(")]
        script = r"""
import assert from "node:assert/strict";
const camera = {label:"fake_device_0", id:"cam", getSettings:()=>({deviceId:"cam-device"})};
const mic = {label:"Fake Default Audio Input"};
const settings = {deviceId:"separate", width:800, height:600};
const screen = {label:"Screen", id:"desktop", kind:"video", readyState:"live", getSettings:()=>settings};
/* inputs */
assert.equal(testInput("camera", camera), true);
assert.equal(testInput("microphone", mic), true);
for (const track of [screen, {label:"Webcam"}, {label:"Microphone"}, {label:"Fake Audio Input (USB)"}]) {
  assert.equal(testInput("camera", track), false);
  assert.equal(testInput("microphone", track), false);
}
assert.equal(testInput("camera", mic), false);
assert.equal(testInput("microphone", camera), false);
function standalone(syntheticDesktop, task = "display", track = screen) {
  const p = {syntheticDesktop};
  /* standalone */
  return desktopSource(track);
}
/* meeting */
const valid = (track=screen, cam=camera, audio=mic) => desktopSource(track, cam, audio);
assert.equal(valid(), true);
assert.equal(standalone(true), true);
assert.equal(standalone(false), false);
assert.equal(standalone(true, "camera"), false);
assert.equal(valid(screen, {...camera, label:"Webcam"}), false);
assert.equal(valid(screen, camera, {label:"Microphone"}), false);
assert.equal(valid({...screen, id:camera.id}), false);
for (const label of ["fake_device_1", "Screen clone", "window", ""]) {
  assert.equal(valid({...screen, label}), false);
  assert.equal(standalone(true, "display", {...screen, label}), false);
}
for (const displaySurface of ["window", "browser", "", null, undefined, "bogus", "monitor"]) {
  settings.displaySurface = displaySurface;
  assert.equal(valid(), displaySurface === "monitor");
  assert.equal(standalone(true), displaySurface === "monitor");
}
delete settings.displaySurface;
settings.deviceId = "cam-device";
assert.equal(valid(), false);
settings.deviceId = "";
assert.equal(standalone(true), false);
const source = {type:"media-source", kind:"video", trackIdentifier:screen.id, frames:3};
const outbound = {type:"outbound-rtp", kind:"video", mediaSourceId:"src", framesEncoded:3};
const reports = new Map([["video-out", outbound], ["src", source]]);
const sender = {track:screen, getStats:async () => reports};
assert.equal(await transmitting(screen), true);
for (const [target,key,value] of [
  [sender,"track",camera], [source,"trackIdentifier",camera.id], [source,"kind","audio"],
  [source,"type","codec"], [source,"frames",0], [outbound,"mediaSourceId","unknown"],
  [outbound,"framesEncoded",0], [screen,"readyState","ended"],
]) {
  const original = target[key];
  target[key] = value;
  assert.equal(await transmitting(screen), false);
  target[key] = original;
}
reports.set("second", {...outbound});
assert.equal(await transmitting(screen), false);
"""
        subprocess.run(["node", "--input-type=module", "-"], text=True, timeout=8, check=True,
                       input=script.replace("/* inputs */", inputs).replace("/* standalone */", direct)
                       .replace("/* meeting */", predicates))


class PairedTurnTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.relay = server = conference_relay.MeetingRelay()
        server.transport = Mock()
        server.issued = True
        server.lab = SimpleNamespace(errors=[])
        self.clients = [(conference_relay.IP, 40000 + i) for i in range(2)]
        self.addAsyncCleanup(server.stop)

    def request(self, side, method, attrs, *, key=None, source=None):
        from aioice import stun
        user = self.relay.users[side][0]
        msg = stun.Message(method, stun.Class.REQUEST, attributes={
            "USERNAME": user, "NONCE": self.relay.nonce, "REALM": conference_relay.REALM, **attrs})
        msg.add_message_integrity(key or self.relay.keys[user][1])
        self.relay.datagram_received(bytes(msg), source or self.clients[side])

    async def allocate(self):
        from aioice import stun
        server = self.relay

        async def endpoint(factory, *, local_addr):
            self.assertEqual(local_addr, (conference_relay.IP, 0))
            node = factory()
            transport = Mock()
            transport.get_extra_info.return_value = conference_relay.IP, 50000 + node.side
            node.connection_made(transport)
            return transport, node

        with patch.object(asyncio.get_running_loop(), "create_datagram_endpoint", endpoint):
            for side in range(2):
                self.request(side, stun.Method.ALLOCATE, {"REQUESTED-TRANSPORT": 17})
            await asyncio.gather(*server.pending.values())
        self.assertFalse(server.lab.errors)
        self.assertEqual(len(server.sockets), 2)
        return [server.clients[address] for address in self.clients]

    async def test_each_observation_requires_fresh_bytes_in_both_directions_and_current_permissions(self):
        from aioice import stun
        server = self.relay
        pair = await self.allocate()
        for node in pair:
            self.request(node.side, stun.Method.CHANNEL_BIND,
                         {"CHANNEL-NUMBER": 0x4000, "XOR-PEER-ADDRESS": pair[1 - node.side].address})
        self.assertFalse(server.lab.errors)
        with self.assertRaises(StepError):
            server.receipt()
        for side, node in enumerate(pair):
            opposite = pair[1 - side]
            data = bytes([side]) * (36 + side)
            frame = struct.pack("!HH", 0x4000, len(data)) + data
            server.datagram_received(frame, node.source)
            node.transport.sendto.assert_called_once_with(data, opposite.address)
            opposite.datagram_received(data, node.address)
            server.transport.sendto.assert_called_with(frame, opposite.source)
            if side == 0:
                with self.assertRaises(StepError):
                    server.receipt()
        self.assertEqual(server.receipt(), {"allocations": [1, 1], "forwardedBytes": [37, 36]})
        with self.assertRaises(StepError):
            server.receipt()
        self.request(0, stun.Method.REFRESH, {"LIFETIME": 0})
        pair[0].transport.close.assert_called_once()
        self.assertFalse(pair[1].permissions or pair[1].channels)
        server.datagram_received(frame, pair[1].source)
        self.assertEqual(len(server.lab.errors), 1)
        await server.stop()
        self.assertFalse(server.clients or server.sockets or server.users or server.keys)

    async def test_no_stale_credentials_wrong_ownership_unapproved_port_or_arbitrary_destination(self):
        from aioice import stun
        server = self.relay
        self.request(0, stun.Method.ALLOCATE, {"REQUESTED-TRANSPORT": 17}, key=b"stale")
        self.assertEqual(len(server.lab.errors), 1)
        self.assertFalse(server.pending or server.clients)
        server.lab.errors.clear()
        a, b = await self.allocate()
        self.request(0, stun.Method.REFRESH, {"LIFETIME": 0}, source=b.source)
        for target in (a.address, ("127.0.0.1", 50001), (conference_relay.IP, 8)):
            self.request(0, stun.Method.CREATE_PERMISSION, {"XOR-PEER-ADDRESS": target})
        for target in (a.address, b.address, ("127.0.0.1", 53)):
            packet = stun.Message(stun.Method.SEND, stun.Class.INDICATION,
                                  attributes={"XOR-PEER-ADDRESS": target, "DATA": b"not-allowed"})
            server.datagram_received(bytes(packet), a.source)
        self.assertEqual(len(server.lab.errors), 7)
        self.assertFalse(a.permissions or b.permissions)
        a.transport.sendto.assert_not_called()
        b.transport.sendto.assert_not_called()

    async def test_mapping_probe_needs_an_authenticated_address_and_is_never_media(self):
        from aioice import stun
        server = self.relay
        probe = stun.Message(stun.Method.BINDING, stun.Class.REQUEST)
        source = conference_relay.IP, 40320
        server.datagram_received(bytes(probe), source)
        server.transport.sendto.assert_not_called()
        await self.allocate()
        response, = [stun.parse_message(call.args[0]) for call in server.transport.sendto.call_args_list
                     if call.args[1] == source]
        self.assertEqual(response.transaction_id, probe.transaction_id)
        self.assertEqual(response.message_class, stun.Class.RESPONSE)
        self.assertEqual(response.attributes["XOR-MAPPED-ADDRESS"], source)
        self.assertFalse(server.received or server.bindings or server.lab.errors)
        with self.assertRaises(StepError):
            server.receipt()
        server.transport.sendto.reset_mock()
        server.datagram_received(bytes(probe), ("192.0.2.1", 40123))
        probe.add_fingerprint()
        server.datagram_received(bytes(probe), source)
        malformed = bytearray(bytes(probe)[:20])
        malformed[2:8] = bytes(6)
        server.datagram_received(bytes(malformed), source)
        self.assertEqual(len(server.lab.errors), 2)
        server.transport.sendto.assert_not_called()
        await server.stop()
        self.assertEqual(len(server.lab.errors), 3)

    async def test_close_drains_only_a_known_channel_and_never_forwards_or_counts_late_bytes(self):
        from aioice import stun
        server = self.relay
        pair = await self.allocate()
        with self.assertRaises(StepError):
            await server.finish()
        for node in pair:
            other = pair[1-node.side]
            self.request(node.side, stun.Method.CHANNEL_BIND,
                         {"CHANNEL-NUMBER": 0x4000, "XOR-PEER-ADDRESS": other.address})
            node.datagram_received(b"live", other.address)
        server.receipt()
        await server.finish()
        self.request(0, stun.Method.REFRESH, {"LIFETIME": 0})
        with self.assertRaises(StepError):
            await server.retirement()
        frame = struct.pack("!HH", 0x4000, 4) + b"late"
        server.datagram_received(frame, pair[1].source)
        pair[1].datagram_received(b"late", pair[0].address)
        pair[1].transport.sendto.assert_not_called()
        self.assertFalse(server.lab.errors)
        with self.assertRaises(StepError):
            server.receipt()
        self.request(1, stun.Method.REFRESH, {"LIFETIME": 0})
        async with asyncio.timeout(2):
            while server.clients:
                await asyncio.sleep(.01)
        self.assertEqual(await server.retirement(), {"closedAllocations": [1, 1], "addressProbes": 0,
                                                     "discardedOnClose": 2})
        for node in pair:
            node.transport.close.assert_called_once()
            server.datagram_received(frame, node.source)
        self.assertEqual(len(server.lab.errors), 2)
        with self.assertRaises(StepError):
            await server.retirement()
