import assert from "node:assert/strict";
import test from "node:test";
import { createPacer } from "./zmodem-pacing.cjs";

test("small reads keep the 4 MiB/s wire budget with coarse timers", () => {
  for (const size of [512, 1024, 8192, 65536]) {
    let elapsed = 0;
    const pace = createPacer(4 * 1024 * 1024, () => elapsed);
    for (let sent = 0; sent < 32 * 1024 * 1024; sent += size) {
      elapsed += Math.ceil(pace(size) / 16) * 16;
    }
    assert.ok(elapsed >= 8000 && elapsed < 8016, String(elapsed));
  }
});

test("existing backpressure counts toward the transfer time", () => {
  let now = 1000;
  const pace = createPacer(1000, () => now);
  assert.equal(pace(10), 10);
  now += 35;
  assert.equal(pace(20), 0);
  assert.equal(pace(10), 5);
});
