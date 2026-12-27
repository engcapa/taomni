// Recognize one exact AppKit alert in the isolated QA process. Never enter a
// WebArea, click a different dialog, or send a global key or pointer event.
ObjC.import("AppKit");
const env = $.NSProcessInfo.processInfo.environment;
const read = key => ObjC.unwrap(env.objectForKey(key));
const pid = Number(read("QA_HTML_ORIGIN_PID"));
const app = read("QA_HTML_ORIGIN_APPLICATION");
const origin = read("QA_HTML_ORIGIN");
const port = /^http:\/\/127\.0\.0\.1:([0-9]{4,5})$/.exec(origin);
if (!Number.isInteger(pid) || pid < 2 || !app || !port ||
    Number(port[1]) < 1024 || Number(port[1]) > 65535) throw Error("Invalid QA owner or origin");
const title = "Allow one development origin for this preview?";
const message = "Identity: Default\nOrigin: " + origin +
    "\nOnly this local document may use this scheme, host and port. No other origin, proxy, file or system permission is granted. Closing the document or blocking its network ends the grant.";
const yes = "Allow this origin";
function ownerMatches() {
    const running = $.NSWorkspace.sharedWorkspace.runningApplications;
    const pids = [];
    for (let i = 0; i < running.count; i++) {
        const candidate = running.objectAtIndex(i);
        try {
            if (ObjC.unwrap(candidate.executableURL.path) === app) pids.push(Number(candidate.processIdentifier));
        } catch (_) { }
    }
    return pids.length === 1 && pids[0] === pid;
}
if (!ownerMatches()) throw Error("No unique owned QA process");
const process = Application("System Events").processes.whose({unixId: pid})[0];
const indexed = nodes => Array.from({length: nodes.length}, (_, i) => nodes[i]);
const safely = (read, fallback) => { try { return read(); } catch (_) { return fallback; } };
const role = node => safely(() => node.role(), "");
const elements = node => safely(() => indexed(node.uiElements), []);
const names = node => [safely(() => node.name(), ""), safely(() => node.value(), "")];
const layoutRoles = new Set(["AXGroup", "AXLayoutArea", "AXLayoutItem", "AXPane", "AXScrollArea", "AXSplitGroup"]);
function modalRoots() {
    if (!ownerMatches() || !process.frontmost()) return [];
    const roots = [];
    for (const window of indexed(process.windows)) {
        // No traversal into the ordinary window; only actual sheets or modal dialogs.
        const sheets = safely(() => indexed(window.sheets), []);
        roots.push(...(sheets.length ? sheets : elements(window).filter(node => role(node) === "AXSheet")));
        const subrole = safely(() => window.subrole(), "");
        const modal = safely(() => window.attributes.byName("AXModal").value(), false);
        if (["AXDialog", "AXSystemDialog"].includes(subrole) && (modal === true || modal === 1)) roots.push(window);
    }
    return roots;
}
function approval(root) {
    const nodes = [root];
    const labels = [];
    const buttons = [];
    for (let depth = 0, start = 0; depth < 6 && start < nodes.length; depth++) {
        const end = nodes.length;
        for (let i = start; i < end; i++) {
            for (const child of elements(nodes[i])) {
                const kind = role(child);
                if (kind === "AXStaticText") labels.push(...names(child));
                else if (kind === "AXButton") buttons.push(child);
                else if (layoutRoles.has(kind)) nodes.push(child);
            }
            if (nodes.length > 128) return null;
        }
        start = end;
    }
    if (!(names(root).includes(title) || labels.includes(title)) || !labels.includes(message) ||
        buttons.length !== 2) return null;
    const allow = buttons.filter(button => safely(() => button.name() === yes && button.enabled(), false));
    const cancel = buttons.filter(button => safely(() => button.name() === "Cancel" && button.enabled(), false));
    return allow.length === 1 && cancel.length === 1 ? allow[0] : null;
}
const mode = read("QA_HTML_ORIGIN_MODE");
let result;
if (mode === "check") {
    if (!ownerMatches() || !process.frontmost() || !indexed(process.windows).length || modalRoots().length) {
        throw Error("Owned foreground QA window without existing modal is required");
    }
    result = "ready";
} else if (mode === "approve") {
    const deadline = Date.now() + 12000;
    let approved = false;
    while (Date.now() < deadline) {
        const roots = modalRoots();
        if (roots.length === 1 && approval(roots[0])) {
            // Re-resolve the one owned modal and its full text at dispatch time.
            const confirm = modalRoots();
            const button = confirm.length === 1 ? approval(confirm[0]) : null;
            if (!button) throw Error("Owned alert changed before approval");
            button.click();
            approved = true;
            break;
        }
        delay(0.10);
    }
    if (!approved) throw Error("Exact owned AppKit origin alert is unavailable");
    result = "approved";
} else throw Error("Unknown QA approval mode");
result;
