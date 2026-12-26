const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const source = fs.readFileSync(path.join(__dirname, "qa_ui_auto", "html_origin_macos.js"), "utf8");
const origin = "http://127.0.0.1:32101";
const title = "Allow one development origin for this preview?";
const message = "Identity: Default\nOrigin: " + origin +
    "\nOnly this local document may use this scheme, host and port. No other origin, proxy, file or system permission is granted. Closing the document or blocking its network ends the grant.";

function exercise(options = {}) {
    let clicks = 0;
    let now = 0;
    function node(role, name, value, children, enabled = true) {
        return {role: () => role, name: () => name, value: () => value,
            uiElements: children || [], enabled: () => enabled,
            click: () => { clicks++; }};
    }
    const approve = node("AXButton", "Allow this origin", "", [], options.enabled !== false);
    const cancel = node("AXButton", "Cancel", "", []);
    const alert = node("AXSheet", title, "", [
        node("AXStaticText", title, title, []),
        node("AXStaticText", "", options.message || message, []),
        node(options.webArea ? "AXWebArea" : "AXGroup", "", "", [approve, cancel]),
    ]);
    const window = node("AXWindow", "Taomni", "", []);
    window.sheets = options.noModal ? [] : options.multiple ? [alert, alert] : [alert];
    window.subrole = () => "AXStandardWindow";
    const proc = {frontmost: () => options.frontmost !== false, windows: [window]};
    const app = {executableURL: {path: "/qa/app"}, processIdentifier: options.pid || 74};
    const sandbox = {
        ObjC: {import() {}, unwrap: value => value},
        $: {NSProcessInfo: {processInfo: {environment: {objectForKey: key => ({
            QA_HTML_ORIGIN_PID: "74", QA_HTML_ORIGIN_APPLICATION: "/qa/app", QA_HTML_ORIGIN: origin,
            QA_HTML_ORIGIN_MODE: options.mode || "approve",
        })[key]}}},
        NSWorkspace: {sharedWorkspace: {runningApplications: {count: 1, objectAtIndex: () => app}}}},
        Application: () => ({processes: {whose: () => [proc]}}),
        Date: {now: () => (now += 1000)}, delay() {},
    };
    let result, error;
    try { result = vm.runInNewContext(source, sandbox); }
    catch (value) { error = value; }
    return {result, error, clicks};
}

test("one exact owned native modal is clicked once", () => {
    const value = exercise();
    assert.equal(value.error, undefined);
    assert.equal(value.result, "approved");
    assert.equal(value.clicks, 1);
});
test("wrong text, multiple alerts, unavailable owner and web content never get approval", () => {
    for (const options of [{message: message.replace(origin, "http://127.0.0.1:32102")},
        {multiple: true}, {pid: 75}, {enabled: false}, {frontmost: false}, {webArea: true}]) {
        const value = exercise(options);
        assert.ok(value.error);
        assert.equal(value.clicks, 0);
    }
});

test("read-only preflight requires an owned foreground window with no modal", () => {
    const value = exercise({mode: "check", noModal: true});
    assert.equal(value.error, undefined);
    assert.equal(value.result, "ready");
    assert.equal(value.clicks, 0);
    for (const options of [{mode: "check"}, {mode: "check", frontmost: false, noModal: true}]) {
        const denied = exercise(options);
        assert.ok(denied.error);
        assert.equal(denied.clicks, 0);
    }
});
