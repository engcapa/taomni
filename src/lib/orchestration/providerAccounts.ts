import { type BillingProvider } from "./billingProvider";
import { validLimit, type ProviderLimit, type RecheckReceipt } from "./providerLimit";
import { fields } from "./workerOperation";
import { validCeiling, type ChargeCeiling } from "./chargeCeiling";

export type Provider = BillingProvider;
export type Identity = {
  slotRef: string;
  accountAlias: string;
  instanceAlias: string;
  credentialGeneration: string;
  active: boolean;
  rotateAtMs?: number;
  modelBroker?: boolean;
  ceiling?: ChargeCeiling | null;
  limit?: ProviderLimit | null;
};
export type NextWindow = {
  slotRef: string;
  credentialGeneration: string;
  startsAtMs: number;
  expiresAtMs: number;
};

export type Catalog = {
  nextWindows?: NextWindow[];
  windowSeries?: NextWindow[];
  generation: string;
  provider: Provider;
  items: Identity[];
  review: string;
  unavailable: number;
  requiresSelection: boolean;
  recheckReceipt?: RecheckReceipt;
  rotationReceipt?: {
    kind: "schedule" | "scheduleNext" | "cancel" | "scheduleSeries" | "cancelSeries";
    windows?: NextWindow[];
    approvedAtMs?: number;
    expiresAtMs?: number;
    atMs: number;
    slotRef: string;
    review: string;
  };
  rotation?: {
    atMs: number;
    slotRef: string;
    accountAlias: string;
    credentialGeneration: string;
    available: boolean;
    nextWindow?: NextWindow;
    series?: { windows: NextWindow[]; approvedAtMs: number; verified: boolean };
  } | null;
};

function digest(value: unknown): value is string {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
}

function validTime(ms: number) {
  return Number.isSafeInteger(ms) && ms > 0 && ms <= 8_640_000_000_000_000;
}

function validGeneration(version: string) {
  return typeof version === "string" && /^[1-9]\d{0,18}$/.test(version) && BigInt(version) < (1n << 63n);
}

function sameAccount(current: Identity, next: Identity) {
  return current.accountAlias === next.accountAlias && current.instanceAlias === next.instanceAlias
    && current.ceiling?.requestNanoUsd === next.ceiling?.requestNanoUsd
    && current.ceiling?.requests === next.ceiling?.requests && !!current.modelBroker === !!next.modelBroker;
}

function validFuture(row: NextWindow, current: Identity, known: Set<string>) {
  return !!row && fields(row, 4) && digest(row.slotRef) && !known.has(row.slotRef)
    && validTime(row.startsAtMs) && validTime(row.expiresAtMs) && row.startsAtMs < row.expiresAtMs
    && validGeneration(row.credentialGeneration) && BigInt(row.credentialGeneration) > BigInt(current.credentialGeneration);
}

function sameWindow(a: NextWindow, b: NextWindow) {
  return a.slotRef === b.slotRef && a.credentialGeneration === b.credentialGeneration
    && a.startsAtMs === b.startsAtMs && a.expiresAtMs === b.expiresAtMs;
}

function ordered(windows: NextWindow[], minimum: number) {
  if (!Array.isArray(windows) || windows.length < minimum || windows.length > 7) return false;
  const used = new Set<string>();
  return windows.every((row, index) => {
    if (!row || !fields(row, 4) || !digest(row.slotRef) || used.has(row.slotRef)
      || !validTime(row.startsAtMs) || !validTime(row.expiresAtMs) || row.startsAtMs >= row.expiresAtMs
      || !validGeneration(row.credentialGeneration)) return false;
    used.add(row.slotRef);
    return !index || (windows[index - 1].expiresAtMs === row.startsAtMs
      && BigInt(windows[index - 1].credentialGeneration) < BigInt(row.credentialGeneration));
  });
}

function validSeries(report: Catalog, known: Set<string>) {
  const proposed = report.windowSeries;
  const plan = report.rotation;
  if (Object.hasOwn(report, "windowSeries")) {
    const first = report.nextWindows;
    if (plan || !first || first.length !== 1 || !proposed || !ordered(proposed, 2)
      || !sameWindow(first[0], proposed[0]) || proposed.length + report.items.length + report.unavailable > 33
      || proposed.slice(1).some((row) => known.has(row.slotRef))) return false;
  }
  if (!plan || !Object.hasOwn(plan, "series")) return true;
  const series = plan.series;
  if (!series || !fields(series, 3) || !validTime(series.approvedAtMs) || series.approvedAtMs > Date.now()
    || series.approvedAtMs >= plan.atMs
    || typeof series.verified !== "boolean" || !ordered(series.windows, 1)) return false;
  const first = series.windows[0];
  if (first.slotRef !== plan.slotRef || first.credentialGeneration !== plan.credentialGeneration
    || first.startsAtMs !== plan.atMs || (plan.nextWindow && !sameWindow(first, plan.nextWindow))) return false;
  // The owner must still be able to inspect and cancel a plan with missing
  // documents. A verified sequence requires every remaining future slot.
  return !series.verified || (!!plan.nextWindow && !plan.available
    && series.windows.length + report.items.length + report.unavailable <= 33
    && !series.windows.some((row) => known.has(row.slotRef)));
}

// Inventory reads and direct activation return a fresh inventory only.
// Rotation and availability decisions each have their own receipt.
export function catalogOnly(report: Catalog, generation: string, provider: Provider) {
  return matches(report, generation, provider)
    && !Object.hasOwn(report, "rotationReceipt") && !Object.hasOwn(report, "recheckReceipt");
}

export function matches(report: Catalog, generation: string, provider: Provider) {
  if (!report || report.generation !== generation || report.provider !== provider || !digest(report.review)
    || (Object.hasOwn(report, "rotationReceipt") && Object.hasOwn(report, "recheckReceipt"))
    || typeof report.requiresSelection !== "boolean" || !Number.isInteger(report.unavailable) || report.unavailable < 0
    || !Array.isArray(report.items) || report.items.length + report.unavailable > 33) return false;
  const known = new Set<string>();
  let active = 0;
  for (const item of report.items) {
    if (provider === "deepseek" && (!item?.modelBroker || item.ceiling?.requests !== 1
      || Object.keys(item.ceiling).length !== 3)) return false;
    if (provider === "google-gemini" && (!item?.modelBroker || (item.ceiling && item.ceiling.requests !== 1))) return false;
    if (!item || !validLimit(item.limit, provider, item.modelBroker) || !validCeiling(item.ceiling) || (item.ceiling && !item.modelBroker)
      || (item.modelBroker !== undefined && typeof item.modelBroker !== "boolean") || !digest(item.slotRef) || known.has(item.slotRef) || typeof item.active !== "boolean"
      || ![item.accountAlias, item.instanceAlias].every((v) => typeof v === "string" && /^[a-f0-9]{16}$/.test(v))
      || !validGeneration(item.credentialGeneration)) return false;
    known.add(item.slotRef);
    if (item.active) active += 1;
  }
  if (active > (report.requiresSelection ? 0 : 1)) return false;
  const current = report.items.find((row) => row.active);
  const plan = report.rotation;
  for (const row of report.items) {
    if (row.rotateAtMs !== undefined && (plan || !current || row.active || !validTime(row.rotateAtMs)
      || !sameAccount(current, row) || BigInt(row.credentialGeneration) <= BigInt(current.credentialGeneration))) return false;
  }
  const windows = report.nextWindows;
  if (windows !== undefined) {
    if (plan || !current || !Array.isArray(windows) || !windows.length
      || windows.length + report.items.length + report.unavailable > 33) return false;
    for (const [index, row] of windows.entries()) {
      if (!validFuture(row, current, known) || row.startsAtMs !== windows[0].startsAtMs
        || (index > 0 && BigInt(row.credentialGeneration) <= BigInt(windows[index - 1].credentialGeneration))) return false;
      known.add(row.slotRef);
    }
  }
  if (!validSeries(report, known)) return false;
  if (plan === undefined || plan === null) return true;
  if (!validTime(plan.atMs) || !digest(plan.slotRef) || !validGeneration(plan.credentialGeneration)
    || typeof plan.accountAlias !== "string" || !/^[a-f0-9]{16}$/.test(plan.accountAlias)
    || typeof plan.available !== "boolean" || (!current && !report.requiresSelection)) return false;
  if (current && (plan.accountAlias !== current.accountAlias
    || BigInt(plan.credentialGeneration) <= BigInt(current.credentialGeneration))) return false;
  if (plan.nextWindow !== undefined) {
    return !!current && !plan.available && report.items.length + report.unavailable < 33
      && validFuture(plan.nextWindow, current, known) && plan.nextWindow.startsAtMs === plan.atMs
      && plan.nextWindow.slotRef === plan.slotRef && plan.nextWindow.credentialGeneration === plan.credentialGeneration;
  }
  const target = report.items.find((row) => row.slotRef === plan.slotRef);
  return plan.available === !!target && (!target || (!target.active && target.accountAlias === plan.accountAlias
    && target.credentialGeneration === plan.credentialGeneration && (!current || sameAccount(current, target))));
}

export function sameIdentity(one: Identity, two: Identity) {
  return one.slotRef === two.slotRef && sameAccount(one, two)
    && one.credentialGeneration === two.credentialGeneration;
}

export function rotationApplied(before: Catalog, after: Catalog, next?: Identity) {
  if (!matches(after, before.generation, before.provider) || before.review === after.review) return false;
  const receipt = after.rotationReceipt;
  if (before.rotation?.series || after.rotation?.series || !receipt || !fields(receipt, 4)
    || receipt.review !== before.review || receipt.kind !== (next ? "schedule" : "cancel")
    || receipt.slotRef !== (next?.slotRef ?? before.rotation?.slotRef)
    || receipt.atMs !== (next?.rotateAtMs ?? before.rotation?.atMs)) return false;
  const current = before.items.find((row) => row.active);
  const updated = after.items.find((row) => row.active);
  if (!next) {
    return !!before.rotation && after.rotation === null && (updated ? !!current && sameIdentity(current, updated)
      : after.requiresSelection);
  }
  return !!current && !!updated && sameIdentity(current, updated)
    && after.rotation?.available && after.rotation.slotRef === next.slotRef
    && after.rotation.atMs === next.rotateAtMs && after.items.some((row) => sameIdentity(row, next));
}

export function nextWindowApplied(before: Catalog, after: Catalog, row: NextWindow) {
  if (!matches(after, before.generation, before.provider) || after.review === before.review
    || !before.nextWindows?.some((choice) => sameWindow(row, choice))) return false;
  const receipt = after.rotationReceipt;
  const plan = after.rotation?.nextWindow;
  const original = before.items.find((choice) => choice.active);
  const current = after.items.find((choice) => choice.active);
  return !after.rotation?.series && !!receipt && fields(receipt, 5) && receipt.kind === "scheduleNext" && receipt.review === before.review
    && receipt.slotRef === row.slotRef && receipt.atMs === row.startsAtMs && receipt.expiresAtMs === row.expiresAtMs
    && !!plan && sameWindow(row, plan) && !!original && !!current && sameIdentity(original, current);
}

export function seriesApplied(before: Catalog, after: Catalog, rows: NextWindow[], cancel: boolean) {
  if (!matches(after, before.generation, before.provider) || before.review === after.review
    || !ordered(rows, cancel ? 1 : 2) || after.recheckReceipt !== undefined) return false;
  const expected = cancel ? before.rotation?.series : after.rotation?.series;
  const receipt = after.rotationReceipt;
  if (!expected || !receipt || !fields(receipt, 6) || receipt.kind !== (cancel ? "cancelSeries" : "scheduleSeries")
    || receipt.review !== before.review || receipt.atMs !== rows[0].startsAtMs || receipt.slotRef !== rows[0].slotRef
    || receipt.approvedAtMs !== expected.approvedAtMs || !receipt.windows || !ordered(receipt.windows, 1)
    || rows.length !== receipt.windows.length || rows.length !== expected.windows.length
    || !rows.every((row, i) => sameWindow(row, receipt.windows![i]) && sameWindow(row, expected.windows[i]))) return false;
  const original = before.items.find((row) => row.active);
  const current = after.items.find((row) => row.active);
  if (cancel) return after.rotation === null && (current ? !!original && sameIdentity(original, current) : after.requiresSelection);
  return !!original && !!current && sameIdentity(original, current) && !before.rotation && expected.verified
    && !!before.windowSeries && before.windowSeries.length >= rows.length
    && rows.every((row, i) => sameWindow(row, before.windowSeries![i]));
}

export function recheckApplied(before: Catalog, after: Catalog, target: Identity, allow: boolean) {
  const receipt = after?.recheckReceipt;
  if (!matches(after, before.generation, before.provider) || after.review === before.review || !target.active
    || target.limit?.phase !== (allow ? "review" : "armed") || !receipt || !fields(receipt, 3)
    || receipt.review !== before.review || receipt.slotRef !== target.slotRef || receipt.allow !== allow) return false;
  const row = after.items.find((item) => item.active);
  const limit = row?.limit;
  return !!row && sameIdentity(target, row) && !!limit && limit.cause === target.limit.cause
    && limit.observedAtMs === target.limit.observedAtMs && limit.retryAtMs === target.limit.retryAtMs
    && limit.outage?.status === target.limit.outage?.status && limit.outage?.seenAtMs === target.limit.outage?.seenAtMs
    && limit.revision !== target.limit.revision && limit.phase === (allow ? "armed" : "review")
    && (!allow || (limit.expiresAtMs !== null && limit.expiresAtMs > Date.now()));
}
