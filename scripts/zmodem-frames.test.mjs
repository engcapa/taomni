import test from "node:test";
import assert from "node:assert/strict";
import Zmodem from "zmodem.js";

test("acknowledge a ZCRCW and accept the next ZDATA at the correct offset", async () => {
  const receiver = new Zmodem.Session.Receive();
  const encoder = new Zmodem.ZDLE();
  encoder.set_escape_ctrl_chars(true);
  const responses = [];
  const content = [];
  let accepted;
  receiver.set_sender(bytes => responses.push(bytes));
  receiver.on("offer", offer => {
    accepted = offer.accept({ on_input: data => content.push(...data) });
  });
  receiver.start();
  const send = (name, offset, data, marker) => {
    const header = Zmodem.Header.build(name, offset).to_binary16(encoder);
    const payload = data ? Zmodem.Subpacket.build(data, marker).encode16(encoder) : [];
    receiver.consume(header.concat(payload));
  };
  send("ZFILE", undefined, [...Buffer.from("sample.bin\u00004 0 0 0")], "end_ack");
  send("ZDATA", 0, [1, 2], "end_ack");
  assert.deepEqual(responses.at(-1), Zmodem.Header.build("ZACK", [2,0,0,0]).to_hex());
  send("ZDATA", 2, [3, 4], "end_no_ack");
  send("ZEOF", 4);
  await accepted;
  assert.deepEqual(content, [1,2,3,4]);
});
