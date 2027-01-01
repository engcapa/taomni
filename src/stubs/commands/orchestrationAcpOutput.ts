import type { StubState } from "./orchestrationSeed";

// Browser previews have no worker. The report action must never appear to succeed.
const expiry = new WeakMap<StubState, number>();

export function offlineOutputFixture(args: Record<string, unknown>, state: StubState) {
  const query = new URLSearchParams(location.search);
  const mac = query.get("fleetFixture") === "acp-macos";
  const linuxText = query.get("fleetFixture") === "acp-linux" && !query.has("workspace");
  const linuxWorkspace = query.get("fleetFixture") === "acp-linux-workspace" && query.get("workspace") === "1";
  if ((!linuxWorkspace && !linuxText && !mac && query.get("fleetFixture") !== "acp-text") || query.get("output") !== "1") return undefined;
  const workspace = query.get("workspace") === "1";
  const peerRef = (linuxWorkspace ? "4" : workspace ? (mac ? "8" : "9") : mac ? "e" : linuxText ? "3" : "d").repeat(64);
  const request = args.request as Record<string, unknown> | undefined;
  const action = request?.action as Record<string, unknown> | undefined;
  const target = { generation: state.generation, runId: "run-billing-1", taskId: "T-141",
    dispatchId: "disp-141", revision: "4", peerRef };
  if (!request || Object.keys(request).length !== 7
    || !Object.entries(target).every(([key, value]) => request[key] === value)
    || !action) throw new Error("Native review required");
  const expiresAtMs = expiry.get(state) ?? Date.now() + 295_000;
  expiry.set(state, expiresAtMs);
  const original = query.has("original") ? { kind: workspace ? "snapshot" : "document", files: workspace ? 3 : 1,
    release: "c".repeat(64) } : undefined;
  const last = query.get("follow") === "last";
  const fixture = query.get("turnFile");
  const prior = fixture === "known";
  const first = { turn: 2, release: "f".repeat(64), bytes: 51 };
  const series = query.has("turnSeries");
  const group = workspace && original && series ? query.get("turnWorkspace") : null;
  const documents = series && fixture === "many" ? [first, { turn: 4, release: "1".repeat(64), bytes: 207 }] : undefined;
  const sources = group ? query.get("turnSources") : null;
  const tables = group ? query.get("turnTables") : null;
  const quotedTables = group ? query.get("turnQuotedTables") : null;
  const columns = group ? query.get("turnColumns") : null;
  const objects = group ? query.get("turnObjects") : null;
  const records = group ? query.get("turnRecords") : null;
  const jsonl = group ? query.get("turnJsonl") : null;
  const ndjson = group ? query.get("turnNdjson") : null;
  const tsv = group ? query.get("turnTsv") : null;
  const priorFile = ndjson === "reviewAlias" ? { ...first, files: 2, ndjson: true, release: "b".repeat(64) }
    : ndjson === "prior" ? { ...first, files: 2, ndjson: true }
    : jsonl === "prior" ? { ...first, files: 2, jsonl: true }
    : tsv === "prior" ? { ...first, files: 2, tsv: true }
    : columns === "prior" ? { ...first, files: 2, columns: true }
    : objects === "prior" ? { ...first, files: 2, objects: true }
    : records === "prior" ? { ...first, files: 2, records: true }
    : tables === "prior" ? { ...first, files: 2, tables: true }
    : quotedTables === "prior" ? { ...first, files: 2, quotedTables: true }
    : sources === "prior" ? { ...first, files: 2, sources: true } : group === "prior" ? { ...first, files: 2 } : first;
  const earlier = documents ?? (prior ? [priorFile] : []);
  const added = earlier.length ? { turn: documents ? 6 : 3, release: "2".repeat(64), bytes: 51 } : first;
  if (fixture && (!earlier.length || series) && !last && action.review === "b".repeat(64)) {
    if (jsonl && action.type === "pickTurnJsonl" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (jsonl === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/sample.jsonl", text: "{\"sample\":1,\"value\":-3.00,\"ok\":true}\r\n{\"ok\":false,\"value\":0,\"sample\":2}\r\n", bytes: 73,
          digest: "2f68e53c6ec5519501c6d4df167672db103700610ab56dd27870f14dc26be184" },
        { ordinal: 2, relative: "total.jsonl", text: "{\"count\":5,\"ratio\":0.4}", bytes: 23,
          digest: "59f537b7b6188d1991407072ca743203addbea0ee8df953149779bb8c6f682b0" },
      ];
      if (jsonl === "bad") entries[1].digest = "0".repeat(64);
      if (jsonl === "mixed") entries[0].relative = "sample.json";
      if (jsonl === "drift") entries[1] = { ordinal: 2, relative: "total.jsonl", text: "{\"count\":5,\"ratio\":0.4}\n{\"count\":1,\"ratio\":true}", bytes: 48,
          digest: "65bb61cb608c07c14130898a8b9ac5890f565d1bb624c049b406daa2475e20d2" };
      return { ...target, status: "turnJsonlReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(jsonl === "missing" ? {} : { jsonl: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (ndjson && action.type === "pickTurnNdjson" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (ndjson === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/sample.ndjson", text: "{\"sample\":1,\"value\":-3.00,\"ok\":true}\r\n{\"ok\":false,\"value\":0,\"sample\":2}\r\n", bytes: 73,
          digest: "2f68e53c6ec5519501c6d4df167672db103700610ab56dd27870f14dc26be184" },
        { ordinal: 2, relative: "total.ndjson", text: "{\"count\":5,\"ratio\":0.4}\n", bytes: 24,
          digest: "63787c3a9a769112e381988d5691d55dc79e21185276a293d582c09bcc854f26" },
      ];
      if (ndjson === "unterminated") entries[1] = { ordinal: 2, relative: "total.ndjson", text: "{\"count\":5,\"ratio\":0.4}", bytes: 23,
          digest: "59f537b7b6188d1991407072ca743203addbea0ee8df953149779bb8c6f682b0" };
      if (ndjson === "bad") entries[1].digest = "0".repeat(64);
      if (ndjson === "mixed") entries[0].relative = "sample.jsonl";
      if (ndjson === "drift") entries[1] = { ordinal: 2, relative: "total.ndjson", text: "{\"count\":5,\"ratio\":0.4}\n{\"count\":1,\"ratio\":true}\n", bytes: 49,
          digest: "f7252caef08a0480526ec3ae1b54bc9f803549da2b25fa72ec34c3846e7389da" };
      return { ...target, status: "turnNdjsonReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(ndjson === "missing" ? {} : { ndjson: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (tsv && action.type === "pickTurnTsv" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (tsv === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/sample.tsv", text: "sample\tvalue\tok\n1\t-3\ttrue", bytes: 25,
          digest: "5a333be344ba3bf36bdeb7cb597d9b3060fe606be9fa21bde3f5fe5007a2548d" },
        { ordinal: 2, relative: "total.tsv", text: "count\tratio\n5\t0.4", bytes: 17,
          digest: "10d76a4bc958ce41c75ef23a1111c58eb02439b9296becec70597dbbe9e8745d" },
      ];
      if (tsv === "bad") entries[1].digest = "0".repeat(64);
      if (tsv === "mixed") entries[0].relative = "sample.csv";
      if (tsv === "drift") entries[1] = { ordinal: 2, relative: "total.tsv", text: "count\tratio\n5\t0.4\n1\ttrue", bytes: 24,
          digest: "df09f9310a9b51168a254d04592fa96312c0bc3ff4c25d913f46685e7de61428" };
      return { ...target, status: "turnTsvReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(tsv === "missing" ? {} : { tsv: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (columns && action.type === "pickTurnColumns" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (columns === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/baseline.json", text: "{\r\n  \"sample\":[1,2],\r\n  \"ratio\":[-0.4000,-0],\r\n  \"ok\":[true,false]\r\n}\r\n", bytes: 71,
          digest: "ebd46ec6438dc1634897cbb4a6fecbb4229213bcbc4db25b86929cd206801e27" },
        { ordinal: 2, relative: "observed.json", text: "{\"x\":[3.500],\"valid\":[true]}", bytes: 28,
          digest: "694870b4df9d0b88ef55a6fdf8718cd4bd5924759484b8536e94bbfeb50c6b64" },
      ];
      if (columns === "bad") entries[1].digest = "0".repeat(64);
      if (columns === "ragged") entries[1] = { ordinal: 2, relative: "observed.json", text: "{\"x\":[3,4],\"valid\":[true]}", bytes: 26,
          digest: "d2a88dc519bf28396f84c500e00f7738189bd741311010f8fabe0ed43d73cab9" };
      if (columns === "duplicate") entries[1] = { ordinal: 2, relative: "observed.json", text: "{\"x\":[3],\"valid\":[true],\"x\":[2]}", bytes: 32,
          digest: "96687cb65184afb2a5c740453c07394ae83dd71caf96b76a25c360a137781341" };
      if (columns === "mixed") entries[1] = { ordinal: 2, relative: "observed.json", text: "{\"x\":3,\"valid\":true}", bytes: 20,
          digest: "1cdbc89754e32db653040a41e012deac2efd6c3af5515bccf143134683aa4de3" };
      return { ...target, status: "turnColumnsReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(columns === "missing" ? {} : { columns: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (objects && action.type === "pickTurnObjects" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (objects === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/before.json", text: "{\r\n  \"ratio\": -0.4000,\r\n  \"ok\": true\r\n}\r\n", bytes: 41,
          digest: "ed164c578dd32442a2c777e95419f3e37ef6f2af50b13142355c161e12ab0c9b" },
        { ordinal: 2, relative: "after.json", text: "{\n\t\"count\": 12, \"valid\": false\n}", bytes: 32,
          digest: "d8533af4249859cdf84135eb87c34c33f30bed9d838a9d584e668f1e519baeed" },
      ];
      if (objects === "bad") entries[1].digest = "0".repeat(64);
      if (objects === "mixed") entries[1] = { ...entries[1], text: '[{"x":1,"y":2}]', bytes: 15,
        digest: "d6554d647dac61426fed91bc6de292f1567581989ba92852d64053b692b05791" };
      if (objects === "duplicate") entries[1] = { ...entries[1], text: '{"x":1,"x":2,"y":0}', bytes: 19,
        digest: "3834c0a643ae61e6cf15ea79d3a13221d688d03bac9f20404ebc12d31b00da8d" };
      return { ...target, status: "turnObjectsReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(objects === "missing" ? {} : { objects: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (records && action.type === "pickTurnRecords" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (records === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, relative: "data/sample.json", text: "[{\"sample\":1,\"value\":-3,\"ok\":true}]", bytes: 35,
          digest: "befc273b24741dbbc8532d0c1aaf8150c6255f8f7219d38afcaed85f011bb8c7" },
        { ordinal: 2, relative: "total.json", text: "[{\"count\":5,\"ratio\":0.4}]", bytes: 25,
          digest: "15e81b3d8789596222914cb22ef12ad1240a2f87dd1881a3cab6640168e9c3bd" },
      ];
      if (records === "bad") entries[1].digest = "0".repeat(64);
      if (records === "mixed") entries[0].relative = "guide.md";
      if (records === "duplicate") entries[1] = { ...entries[1], text: "[{\"x\":1,\"x\":2,\"y\":0}]", bytes: 21,
          digest: "08c49858997912dbc544638c351feaeb26f3d25e14085db5933422f973dac307" };
      return { ...target, status: "turnRecordsReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(records === "missing" ? {} : { records: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (quotedTables && action.type === "pickTurnQuotedTables" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (quotedTables === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, text: '"x","value","ok"\r\n"1","-0.4000","true"\r\n', relative: "data/one.csv", bytes: 40,
          digest: "47f8473eee6f13476adf6e457cc74db45536a089b698d653b72796d213a38bca" },
        { ordinal: 2, text: '"count","ratio"\n"2","0.50"', relative: "two.csv", bytes: 26,
          digest: "fc27eaceaf2879a3f1951609ef148576925742e015ee4fcc8f8697f21c95e2ed" },
      ];
      if (quotedTables === "bad") entries[1].digest = "0".repeat(64);
      if (quotedTables === "mixed") entries[1] = { ...entries[1], text: '"count","ratio"\n2,"0.50"', bytes: 24,
        digest: "c0c59224ff61d5a738bc908623d8b775224fdef7874b723076ce4556bf71dc76" };
      if (quotedTables === "formula") entries[1] = { ...entries[1], text: '"count","ratio"\n"2","=1+2"',
        digest: "77e6eb798cef600e285739c05dccec22841251a5781afbd4ab667af489d2379a" };
      return { ...target, status: "turnQuotedTablesReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(quotedTables === "missing" ? {} : { quotedTables: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (tables && action.type === "pickTurnTables" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (tables === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, text: "sample,value,ok\n1,-3,true", relative: "data/sample.csv", bytes: 25,
          digest: "b858ccd4d0ca97e95d9a6c7914fd74d807b58a92d188455b77108a0b3acc3601" },
        { ordinal: 2, text: "count,ratio\n5,0.4", relative: "total.csv", bytes: 17,
          digest: "6d82493ff74f7b1f6fd47cb5e11897b22aa3acf7d4ee058b5280fd72af14f7b6" },
      ];
      if (tables === "bad") entries[1].digest = "0".repeat(64);
      if (tables === "mixed") entries[0].relative = "guide.md";
      if (tables === "formula") entries[1] = { ...entries[1], text: "count,ratio\n5,=10", digest: "e3d39b8763704af1e64366384f0be06d9374354b5d81075db7f41a7ef7c33ab2" };
      return { ...target, status: "turnTablesReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(tables === "missing" ? {} : { tables: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (sources && action.type === "pickTurnSources" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (sources === "cancel") return Promise.resolve(null);
      const entries = [
        { ordinal: 1, text: "#define SIZE 23", relative: "include/size.h", bytes: 15,
          digest: "b6c55b0fb393ad20acf6d3ffc7963b90f980c2eccf9d53e59431080977cf13c9" },
        { ordinal: 2, text: "pub const SIZE: u32 = 23;", relative: "src/size.rs", bytes: 25,
          digest: "cbab091768932b4201d443271c3283a80038518d7f53117b0901b6ec4067ad5e" },
      ];
      if (sources === "bad") entries[1].digest = "0".repeat(64);
      if (sources === "mixed") entries[0].relative = "guide.md";
      return { ...target, status: "turnSourcesReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, item) => sum + item.bytes, 0),
          ...(sources === "missing" ? {} : { sources: true }) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    if (group && action.type === "pickTurnWorkspace" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)) {
      if (group === "cancel") return Promise.resolve(null);
      const entries = [
          { ordinal: 1, text: "Selected public text <b>one</b>\nLine two", relative: "docs/current.md", bytes: 40,
            digest: "c46d433db0439baef75cd06f1d96d83920fa80193b03e49db855cf44724c5e69" },
          { ordinal: 2, text: "Second public text 新しい例", relative: "changes/next.txt", bytes: 31,
            digest: "85c787f43b7d03780d3ea26c63d04e716ca6b7de3fd41ee7523452c953740046" },
      ];
      if (group === "bad") entries[1].digest = "7".repeat(64);
      return { ...target, status: "turnWorkspaceReady", review: action.review, entries,
        added: { ...added, files: entries.length, bytes: entries.reduce((sum, row) => sum + row.bytes, 0) },
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000) };
    }
    const pick = earlier.length ? action.type === "pickFollowingFile" && Object.keys(action).length === 3
      && JSON.stringify(action.known) === JSON.stringify(earlier)
      : action.type === "pickTurnFile" && Object.keys(action).length === 2;
    if (pick) {
      // Keep a native cancellation distinct from the undefined fallback.
      if (fixture === "cancel") return Promise.resolve(null);
      return { ...target, status: "turnFileReady", added, review: action.review,
        expiresAtMs: Math.min(expiresAtMs, Date.now() + 117_000),
        relative: "examples/summary.md", text: "Public example <b>plain text</b>\nSecond line 文字",
        digest: fixture === "mismatch" ? "a".repeat(64) : "1d3645585396e03ea50e94e85bb0691c5b1ba18d4ccdd4b0d1d72bcd533f8c87" };
    }
    if (action.type === "dismissTurnFile" && Object.keys(action).length === 3 && action.release === added.release) {
      return { dismissed: true };
    }
  }
  if (action.type !== "readText" || Object.keys(action).length !== 1) throw new Error("Native review required");
  return { ...target, expiresAtMs, status: "textReady", review: "b".repeat(64),
    ...(query.has("follow") && (original || !workspace) ? { conversation: { turn: last ? 8 : documents ? 5 : prior ? 2 : 1,
      ...(documents ? { documents } : prior ? { added: priorFile } : {}),
      canFollow: !last, ...(original ? { original } : {}) } } : {}),
    messages: ["Offline example <b>plain text</b>", "Two public entries matched."] };
}
