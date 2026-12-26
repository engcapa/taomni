import assert from "node:assert/strict";
import test from "node:test";
import { cliContractErrors } from "./orchestration-cli-contract.mjs";

test("a domain action must be implemented and cannot substitute for its wire command", () => {
  const source = 'Ok(("domain.execute", json!({"action":"redis.info_readonly"})))';
  const check = (text, handlers) => cliContractErrors(text, ["domain.execute"], handlers);
  const handler = ['"redis.info_readonly" => read_version()'];
  assert.deepEqual(check(source, handler), []);
  assert.match(check(source, [])[0], /domain action/);
  assert.match(check(source.replace("domain.execute", "redis.info_readonly"), handler)[0], /emits command/);
});
