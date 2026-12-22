/** Browser preview of Core decisions. Filesystem and OS observations are native-only. */
import type { BrowserAction, BrowserDownloadOffer } from "../../lib/ipc/browser";
import { browserError, browserQa, emitDownloadDelta, nextId, saveState, type BrowserStubState } from "./browserStubState";
import { setDownloadOwner } from "./browserStubDownloadOwners";
import { pruneOffers, startDownloadTask } from "./browserStubEngine";

function risk(o: BrowserDownloadOffer, name: string) {
  const active = /\.(exe|dll|com|msi|msp|msix|appx|scr|pif|cpl|lnk|url|bat|cmd|ps1|psm1|vbs|vbe|js|jse|wsf|wsh|hta|reg|jar|sh|bash|zsh|command|desktop|app|appimage|dmg|pkg|deb|rpm|apk|html?|xhtml|svgz?|docm|xlsm|pptm|workflow|scpt)$/i;
  const type = o.mime?.split(";")[0]?.trim().toLowerCase() ?? "";
  if (active.test(o.suggestedName) || active.test(name) || /^(text\/(html|javascript)|image\/svg\+xml|application\/(x-(msdownload|executable|dosexec|sh|shellscript|bat|desktop|apple-diskimage)|javascript|java-archive|xhtml\+xml|vnd\.microsoft\.portable-executable))$/.test(type)) return "download-active-content";
  const known: Record<string, string[]> = { "application/pdf": ["pdf"], "image/jpeg": ["jpg", "jpeg", "jpe"], "image/png": ["png"], "image/gif": ["gif"], "image/webp": ["webp"], "application/zip": ["zip"], "application/json": ["json"], "audio/mpeg": ["mp3"], "video/mp4": ["mp4", "m4v"], "application/gzip": ["gz", "tgz"] };
  if (known[type] && [o.suggestedName, name].some(n => !known[type].includes(n.split(".").pop()!.toLowerCase()))) return "download-type-mismatch";
  return null;
}

export function applyStubDownloadChoice(s: BrowserStubState, label: string, a: Extract<BrowserAction, { type: "download.choose" | "download.answer" ;}>): unknown {
  pruneOffers(s);
  const d = a.type === "download.answer" ? s.decisions.find(d => d.decisionId === a.decisionId) : undefined;
  if (a.type === "download.answer" && !d) throw browserError("NOT_FOUND", false, "decision-not-found");
  if (a.type === "download.answer" && d?.taskId && (d.kind === "cleanup" || d.kind === "restart")) {
    if (a.choice !== "keep" && a.choice !== "cancel" && a.choice !== d.kind) throw browserError("UNSUPPORTED", false, "invalid-choice");
    if (a.choice === "restart") s.downloads = s.downloads.filter(task => task.id !== d.taskId);
    if (a.choice === "cleanup") {
      const task = s.downloads.find(task => task.id === d.taskId);
      if (task) { task.canCleanup = false; task.updatedAt = Date.now(); task.version += 1; emitDownloadDelta(s, { task: { ...task } }); }
    }
    s.decisions = s.decisions.filter(old => old.decisionId !== d.decisionId);
    saveState(s); emitDownloadDelta(s, { removedDecisionId: d.decisionId }); return {};
  }
  const id = a.type === "download.choose" ? a.offerId : d?.offerId;
  const offer = s.offers.find(o => o.offerId === id);
  if (!offer || !id) throw browserError("NOT_FOUND", false, "offer-expired");
  const meta = s.offerMeta[id] ?? (s.offerMeta[id] = { existing: false });
  const clear = () => {
for (const v of s.decisions.filter(v => v.offerId === id)) {
      s.decisions = s.decisions.filter(x => x.decisionId !== v.decisionId); saveState(s); emitDownloadDelta(s, { removedDecisionId: v.decisionId });
    }
};
  const present = (kind: string, reason: string, path: string) => {
    const existing = s.decisions.find(v => v.offerId === id && v.kind === kind && v.targetPath === path && v.messageCode === reason);
    if (existing) return { decision: existing };
    clear();
    const decision = { decisionId: nextId(s, "dec"), kind, offerId: id, fileName: path.split(/[\\/]/).pop() || offer.suggestedName, targetPath: path, messageCode: reason };
    setDownloadOwner(s, decision.decisionId, label); s.decisions.push(decision); saveState(s); emitDownloadDelta(s, { decision });
    browserQa.downloads.push({ event: kind + "-decision", offerId: id, taskId: decision.decisionId, ts: Date.now() }); return { decision };
  };
  let path = a.type === "download.choose" ? a.path : d?.targetPath;
  if (!path || (a.type === "download.answer" && a.choice === "cancel")) {
    clear(); s.offers = s.offers.filter(o => o.offerId !== id); delete s.offerMeta[id]; saveState(s); emitDownloadDelta(s, { removedOfferId: id });
    browserQa.downloads.push({ event: "choose-cancelled", offerId: id, ts: Date.now() }); return { cancelled: true };
  }
  const busy = (p: string) => s.downloads.some(v => v.targetPath === p && !["completed", "cancelled"].includes(v.state)) || s.decisions.some(v => v.offerId !== id && v.targetPath === p);
  if (a.type === "download.answer") {
    if (a.choice === "keep") { delete meta.riskPath; clear(); return {}; }
    if (d?.kind === "risk" && a.choice === "allow-once") { meta.riskPath = path; }
    else if (d?.kind === "overwrite" && a.choice === "keep-both") {
      const m = /^(.*?)(\.[^./\\]+)?$/.exec(path)!;
      for (let i = 2; i <= 10000; i++) { const renamed = m[1] + " (" + i + ")" + (m[2] ?? ""); if (!busy(renamed) && !s.downloads.some(v => v.targetPath === renamed)) { path = renamed; break; } }
    } else if (!(d?.kind === "overwrite" && a.choice === "overwrite" && d.messageCode !== "target-reserved")) throw browserError("UNSUPPORTED", false, "invalid-choice");
  }
  const name = path.split(/[\\/]/).pop() || "";
  if (!name || /[\p{Cf}\p{Cc}<>:"|?*]/u.test(name) || /[ .]$/.test(name)) throw browserError("POLICY_DENIED", false, "target-invalid");
  const typeRisk = risk(offer, name);
  const reason = meta.lowSpace ? (typeRisk ? "download-risk-low-space" : "download-low-space") : typeRisk;
  if (reason && meta.riskPath !== path) return present("risk", reason, path);
  if (busy(path)) return present("overwrite", "target-reserved", path);
  const occupied = meta.existing || s.downloads.some(v => v.state === "completed" && v.targetPath === path);
  if (occupied && !(a.type === "download.answer" && d?.kind === "overwrite")) return present("overwrite", "target-exists", path);
  clear(); const task = startDownloadTask(s, id, path); return { taskId: task?.id };
}
