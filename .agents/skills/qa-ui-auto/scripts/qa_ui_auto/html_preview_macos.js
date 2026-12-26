// Translate a QA WebView point to a physical system pointer event.
ObjC.import("AppKit");
ObjC.import("CoreGraphics");
const env = $.NSProcessInfo.processInfo.environment;
const read = key => ObjC.unwrap(env.objectForKey(key));
const application = read("QA_HTML_APPLICATION");
const x = Number(read("QA_HTML_CLIENT_X"));
const y = Number(read("QA_HTML_CLIENT_Y"));
const width = Number(read("QA_HTML_CLIENT_WIDTH"));
const height = Number(read("QA_HTML_CLIENT_HEIGHT"));
if (![x,y,width,height].every(Number.isFinite)) throw new Error("Invalid HTML frame geometry");
const apps = $.NSWorkspace.sharedWorkspace.runningApplications;
const owners = [];
for (let i=0; i<apps.count; i++) {
  const app=apps.objectAtIndex(i);
  try { if (ObjC.unwrap(app.executableURL.path)===application) owners.push(Number(app.processIdentifier)); } catch (_) { }
}
if (owners.length!==1) throw new Error("No unique process for the QA executable");
const events = Application("System Events");
// Calling a JXA collection can re-resolve its results by application
// name. Keep every element indexed below the PID-scoped process instead.
const indexed = (collection) => Array.from({length: collection.length}, (_, i) => collection[i]);
const process = events.processes.whose({unixId:owners[0]})[0];
const browserScope=read("QA_BROWSER_WINDOW_BINDING")==="original-main-v1";
const browserTitle=browserScope ? read("QA_BROWSER_ORIGINAL_MAIN_TITLE") : null;
const action = read("QA_WEBVIEW_POINTER_ACTION");
const confirmClick = !browserScope && action === "click";
if (browserScope && (read("QA_WEBVIEW_POINTER_ACTION")!=="click" || typeof browserTitle!=="string" ||
    !browserTitle.length || browserTitle.length>256 || /[\x00-\x1f\x7f]/.test(browserTitle))) {
  throw Error("Invalid original browser window binding; no click sent");
}
// AX activation is asynchronous. Observe two foreground samples before
// resolving the WebView. An activation request is not itself input evidence.
let focusRequests = 0;
function settleOwnedForeground() {
  if (!process.frontmost()) {
    process.frontmost = true;
    focusRequests++;
  }
  for (let i=0;i<10;i++) {
    const front = process.frontmost();
    $.NSThread.sleepForTimeInterval(0.10);
    if (front && process.frontmost()) return;
  }
  throw Error("Owned QA window did not become foreground; no input sent");
}
// The original-main browser binding must never activate a different window.
if (!browserScope) settleOwnedForeground();
function originalAreas() {
  const all=indexed(process.windows).filter(w=>w.subrole()==="AXStandardWindow");
  let windows=all;
  if (browserScope) {
    if (!process.frontmost()) throw Error("Original browser is no longer foreground; no click sent");
    windows=all.filter(w=>w.name()===browserTitle);
    if (windows.length!==1) throw Error("Cannot uniquely recover original browser window; no click sent");
    const main=windows[0].attributes.byName("AXMain").value();
    if (main!==true && main!==1) throw Error("Original browser is not the main AX window; no click sent");
  }
  const candidates=[];
  for (const window of windows) {
    const nodes=[window];
    for (let depth=0,start=0; depth<8; depth++) {
      const end=nodes.length;
      for(let index=start;index<end;index++) {
        const node=nodes[index];
        let role;
        try { role=node.role(); } catch (_) { continue; }
        if(role==="AXWebArea") {
          try {
            const size=node.size(),position=node.position();
            if(Math.abs(size[0]-width)<=4&&Math.abs(size[1]-height)<=4) {
              const entry = {position,size};
              if (confirmClick) {
                const main = window.attributes.byName("AXMain").value();
                entry.main = main === true || main === 1;
              }
              candidates.push(entry);
            }
          } catch (_) { }
          // Only the outer WebView maps client coordinates. Enumerating document
          // descendants costs an accessibility round trip per node on every key.
          continue;
        }
        try { nodes.push(...indexed(node.uiElements)); } catch (_) { }
      }
      start=end;
    }
  }
  return candidates;
}
let candidates=originalAreas();
// A just-closed native panel can leave the original area's accessibility geometry
// temporarily unpublished. Observe only; never repeat a physical input.
if (browserScope || confirmClick) for (let i=0;i<4 && candidates.length===0;i++) {
  $.NSThread.sleepForTimeInterval(0.10); candidates=originalAreas();
}
if(candidates.length!==1) throw new Error("Cannot uniquely align the QA AXWebArea with its viewport; no click sent");
const area=candidates[0];
function sameArea(confirm) {
  return confirm.length===1 && ["position","size"].every(k=>area[k].every((v,i)=>v===confirm[0][k][i]));
}
if (browserScope) {
  if (!sameArea(originalAreas())) throw Error("Original browser area changed before input; no click sent");
}
function confirmClickForeground() {
  // Native activation and Accessibility queries are asynchronous. If focus
  // disappears during *preparation*, re-observe the same unique area at most
  // twice. Never activate in the original-main binding, retry an input, or
  // accept changed geometry or a different main window.
  for (let i=0;i<3;i++) {
    if (!process.frontmost()) settleOwnedForeground();
    const confirm = originalAreas();
    if (!sameArea(confirm)) throw Error("Owned browser area changed before input; no click sent");
    if (!process.frontmost()) continue;
    if (!confirm[0].main) throw Error("QA WebArea does not belong to the main window; no click sent");
    return;
  }
  throw Error("QA window did not retain pointer focus; no click sent");
}
const px=area.position[0]+x, py=area.position[1]+y;
if(x<=0||y<=0||x>=area.size[0]||y>=area.size[1]) throw new Error("HTML target outside owned WebArea");
const point=$.CGPointMake(px,py);
if (action === "hover") {
  if (!process.frontmost()) throw Error("The QA window lost hover focus; no input sent");
  const move = $.CGEventCreateMouseEvent(null, 5, point, 0);
  if (!move) throw new Error("CoreGraphics mouse move unavailable");
  $.CGEventPost(0, move);
} else if (action === "copy" || action === "shortcut" || action === "open-document") {
  if (!process.frontmost()) throw new Error("The QA window lost keyboard focus");
  events.keystroke(action === "open-document" ? "o" : "s", {using: action === "copy" ? ["command down", "shift down"] : "command down"});
} else if (action === "keys") {
  if (!process.frontmost()) throw new Error("The QA window lost keyboard focus");
  const codes = {"[": 33, "]": 30, Enter: 36, Tab: 48, Space: 49, Backspace: 51, Escape: 53, F10: 109,
    Home: 115, PageUp: 116, Delete: 117, End: 119, F2: 120, PageDown: 121,
    ArrowLeft: 123, ArrowRight: 124, ArrowDown: 125, ArrowUp: 126,
    F1: 122, F3: 99, F4: 118, F5: 96, F6: 97, F7: 98, F8: 100, F9: 101, F11: 103, F12: 111,
    "=": 24, "-": 27, ".": 47, ",": 43, ";": 41};
  const modifiers = {Meta: "command down", Alt: "option down", Control: "control down", Shift: "shift down"};
  for (const chord of JSON.parse(read("QA_WEBVIEW_KEYS"))) {
    const parts = chord.split("+");
    const key = parts.pop();
    const using = parts.map(part => {
      if (!modifiers[part]) throw new Error("Unknown key modifier " + part);
      return modifiers[part];
    });
    if (Object.prototype.hasOwnProperty.call(codes, key)) events.keyCode(codes[key], {using});
    else if (key.length === 1) events.keystroke(key, {using});
    else throw new Error("Unknown key " + key);
    $.NSThread.sleepForTimeInterval(0.15);
  }
} else if (action === "escape" || action === "replace-label") {
  if (!process.frontmost()) throw new Error("The QA window lost keyboard focus");
  if (action === "escape") events.keyCode(53);
  else {
    events.keystroke("a", {using: "command down"});
    events.keystroke("q");
    events.keyCode(120); // F2 commits the draw.io label.
  }
} else {
  const down=$.CGEventCreateMouseEvent(null,1,point,0);
  const up=$.CGEventCreateMouseEvent(null,2,point,0);
  if(!down||!up)throw new Error("CoreGraphics mouse event unavailable; Accessibility/input permission required");
  // Constructing events above does not dispatch them. The last foreground
  // observation is immediately before the one physical pointer sequence.
  if (confirmClick) confirmClickForeground();
  else if (!process.frontmost()) throw new Error("The QA window lost pointer focus; no input sent");
  $.CGEventPost(0,down);
  $.CGEventPost(0,up);
  if (action === "double") {
    $.NSThread.sleepForTimeInterval(0.04);
    $.CGEventSetIntegerValueField(down, 1, 2);
    $.CGEventSetIntegerValueField(up, 1, 2);
    $.CGEventPost(0,down);
    $.CGEventPost(0,up);
  }
  if (action.startsWith("word-text") || action.startsWith("sheet-text")) {
    $.NSThread.sleepForTimeInterval(0.15);
    if (!process.frontmost()) throw new Error("The QA window lost keyboard focus");
    if (action.startsWith("word-text")) {
      events.keyCode(119); // End of the current line.
      events.keyCode(36); // Put the marker in a separate paragraph.
    }
    events.keystroke(action.endsWith("-second") ? "z" : "q");
    if (action.startsWith("sheet-text")) events.keyCode(36);
  }
  if (action === "insert-rectangle") {
    $.NSThread.sleepForTimeInterval(0.15);
    if (!process.frontmost()) throw new Error("QA window lost focus before Insert Rectangle");
    // This key needs to reach the focused opaque diagrams.net frame.
    events.keystroke("d");
  }
}
JSON.stringify({transport:"CoreGraphics OS pointer",pid:owners[0],application,point:{x:px,y:py},webArea:{position:area.position,size:area.size},focusRequests});
