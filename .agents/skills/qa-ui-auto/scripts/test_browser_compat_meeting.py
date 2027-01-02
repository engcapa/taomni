"""Check that a synthetic meeting cannot pass with only a local preview."""
import unittest

from qa_ui_auto.fixtures.browser_compat import conference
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

    def test_display_metadata_and_sender_identity_are_not_interchangeable_with_a_camera(self):
        # Exercise the actual predicates served to Chromium. No device, SDP,
        # DOM, or external network is involved in this negative contract.
        from pathlib import Path
        import subprocess

        fixtures = Path(conference.__file__).parent
        meeting = (fixtures / "conference.html").read_text(encoding="utf-8")
        devices = (fixtures / "document.html").read_text(encoding="utf-8")
        direct = devices[devices.index("function desktopSource(track)"):devices.index("async function presentedDesktop")]
        predicates = meeting[meeting.index("function syntheticPair("):meeting.index("async function receiving(")]
        script = r"""
import assert from "node:assert/strict";
const camera = {label:"fake_device_0", id:"cam", getSettings:()=>({deviceId:"cam-device"})};
const mic = {label:"Fake Default Audio Input"};
const settings = {deviceId:"separate", width:800, height:600};
const screen = {label:"Screen", id:"desktop", kind:"video", readyState:"live", getSettings:()=>settings};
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
                       input=script.replace("/* standalone */", direct).replace("/* meeting */", predicates))
