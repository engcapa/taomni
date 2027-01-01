import type { AccountPage, AccountTurn } from "../../lib/orchestration/providerAccountEvidence";
import type { Provider } from "../../lib/orchestration/providerAccounts";

type Slot = { slotRef: string; accountAlias: string; instanceAlias: string; credentialGeneration: string };
type Sample = { generation: string; review: string; items: Slot[] };

function row(target: Slot, index: number): AccountTurn {
  const credentialGeneration = index === 1 ? "2" : "3";
  const charged = index === 1 || index === 9;
  const cleared = index >= 3;
  const cancelled = index === 8;
  const foreign = index === 1 || index === 9;
  return {
    turnRef: index < 16 ? index.toString(16).repeat(64) : index.toString(16).padStart(64, "0"),
    instanceAlias: target.instanceAlias,
    credentialGeneration,
    sameCredential: credentialGeneration === target.credentialGeneration, bound: index !== 2,
    records: index === 3 ? 2 : index > 3 && index < 8 ? 1 : 0,
    unassignedOnDispatch: index === 4, scopes: 2, heldScopes: cleared ? 0 : 2,
    status: cancelled ? "released" : cleared ? "settled" : charged ? "unknown" : "reserved",
    maxHoldNano: cleared ? null : charged ? "125000000" : "500000000",
    settledNano: cancelled || !cleared ? null : index === 9 ? "125000000" : "8000000",
    invoice: !charged && index !== 3 ? null : {
      revision: index === 9 ? "6" : "2", meteredAtMs: Date.UTC(2025, 0, index), currency: foreign ? "EUR" : "USD",
      totalNano: foreign ? "100000000" : "8000000", budgetNano: foreign ? "125000000" : "8000000",
    },
  };
}

// Explicit, read-only examples. Do not turn a preview of a held amount into
// an account selection, a credential replacement or a successful recheck.
export function accountEvidenceFixture(request: Record<string, unknown>, sample: Sample): AccountPage {
  const query = new URLSearchParams(window.location.search);
  const mode = query.get("accountEvidence");
  const evidence = request.evidence as { slotRef?: string; review?: string; cursor?: AccountPage["next"] };
  const selected = sample.items.find((item) => item.slotRef === evidence?.slotRef);
  if (!selected || (mode !== "1" && mode !== "stale") || evidence.review !== sample.review
    || Object.keys(request).length !== 3 || Object.keys(evidence).length !== 3) throw new Error();
  const pages = query.get("evidencePages");
  const long = request.provider === "codex" && (pages === "complete" || pages === "repeat" || pages === "cursor");
  // A valid candidate envelope with a turn already inspected on the active account.
  const replay = request.provider === "codex" && query.get("evidenceOrigin") === "otherAccount"
    && selected.accountAlias === "b".repeat(16)
    ? sample.items.find((item) => item.accountAlias === "a".repeat(16)) : undefined;
  const total = selected.accountAlias === "a".repeat(16) ? (long ? 25 : 9) : replay ? 1 : 0;
  const checkpoint = (start: number) => (start === 8 ? "e" : start === 16 ? "f" : "d").repeat(64);
  const offset = evidence.cursor?.offset ?? 0;
  if (evidence.cursor !== null && (mode === "stale" || offset >= total || ![8, 16, 24].includes(offset)
    || evidence.cursor?.checkpoint !== checkpoint(offset))) throw new Error();
  const items = Array.from({ length: Math.min(8, total - offset) }, (_, i) => row(replay ?? selected, offset + i + 1));
  if (offset === 16 && pages === "repeat") items[7].turnRef = row(selected, 1).turnRef;
  const usage = query.get("responseUsage");
  if (!offset && items.length > 0 && (usage === "1" || usage === "invalid")) {
    const claude = request.provider === "claude-code";
    items[0].gatewayUsage = {
      requests: 2, measured: 2, inputTokens: 83, outputTokens: 11, cacheRead: usage === "invalid" ? 84 : 60,
      cacheWrite: claude ? 12 : null, reasoning: claude ? null : 4,
    };
    const profile = query.get("messagesProfile");
    if (claude && (profile === "mixed" || profile === "partial" || profile === "invalid")) {
      const partial = profile === "partial";
      items[0].gatewayUsage.reasoning = partial ? null : 4;
      items[0].gatewayUsage.messagesProfile = {
        thinkingReports: partial ? 1 : 2, standardTier: partial ? 0 : 1, priorityTier: 1,
        batchTier: profile === "invalid" ? 1 : 0, standardSpeed: partial ? 0 : 1, fastSpeed: 1,
      };
    }
    const creation = query.get("messagesCache");
    if (claude && (creation === "split" || creation === "invalid")) {
      items[0].gatewayUsage.messagesCache = { ttl5mTokens: 8, ttl1hTokens: creation === "split" ? 4 : 5 };
    }
    const service = query.get("responsesService");
    if (request.provider === "codex" && (service === "partial" || service === "mixed" || service === "invalid")) {
      items[0].gatewayUsage.responsesService = {
        default: service === "mixed" ? 1 : 0, flex: 0, scale: 0,
        priority: service === "partial" ? 0 : 1, fast: service === "invalid" ? 2 : 0,
        ultrafast: 0, auto: service === "partial" ? 1 : 0,
      };
    }
    const estimate = query.get("responseEstimate");
    if (request.provider === "codex" && (estimate === "single" || estimate === "windows" || estimate === "unused"
      || estimate === "handover" || estimate === "chain" || estimate === "invalid")) {
      items[0].invoice = null;
      items[0].gatewayUsage.responsesEstimate = estimate === "single" ? { referenceNanoUsd: "0" } : {
        referenceNanoUsd: "1562", referenceWindows: [
          { requests: 1, referenceNanoUsd: "1311" },
          {
            requests: 1, referenceNanoUsd: estimate === "invalid" ? "250" : "251",
            ...(estimate === "unused" || estimate === "handover" ? { afterUnusedRefresh: true as const } : {}),
            ...(estimate === "handover" ? { afterIssuerChange: true as const } : {}),
            ...(estimate === "chain" ? { afterUnusedRefresh: true as const, issuerChanges: 2 } : {}),
          },
        ],
      };
    }
    // The two amounts add up to exactly USD 94 for 94 tokens. They
    // separately require 48 and 47 whole tokens at the maximum rate.
    const impossible = {
      referenceNanoUsd: "94000000000", referenceWindows: [
        { requests: 1, referenceNanoUsd: "47000000001" },
        { requests: 1, referenceNanoUsd: "46999999999", afterUnusedRefresh: true as const, issuerChanges: 2 },
      ],
    };
    if (request.provider === "codex" && estimate === "overlap") {
      items[0].invoice = null;
      items[0].gatewayUsage.responsesEstimate = impossible;
    }
    const comparison = query.get("responseComparison");
    if (request.provider === "codex" && (comparison === "contrast" || comparison === "invalid" || comparison === "partial")) {
      items[0].records = 2;
      const partial = comparison === "partial";
      if (partial) items[0].gatewayUsage.reasoning = null;
      items[0].gatewayUsage.responsesComparison = {
        agree: 1, different: partial ? 0 : 1, partial: partial ? 1 : 0,
        service: {
          default: 0, flex: 0, scale: 0, priority: comparison === "invalid" ? 0 : 1,
          fast: comparison === "invalid" ? 1 : 0, ultrafast: 0, auto: 0,
        },
      };
    }
    const windows = comparison === "windows" || comparison === "unused" || comparison === "handover"
      || comparison === "chain" || comparison === "overlap" || comparison === "badWindows";
    const debit = comparison === "higher" || windows ? "1312" : comparison === "equal" ? "1311" : comparison === "lower" ? "0" : null;
    if (request.provider === "codex" && (debit !== null
      || comparison === "priced" || comparison === "unpriced" || comparison === "badPrice")) {
      if (debit !== null) {
        Object.assign(items[0], {
          status: "settled", heldScopes: 0, maxHoldNano: null, settledNano: debit, invoice: null,
        });
      }
      items[0].records = query.get("debitGap") === "records" ? 3 : 2;
      items[0].unassignedOnDispatch = query.get("debitGap") === "assignment";
      items[0].gatewayUsage.responsesComparison = {
        agree: 2, different: 0, partial: 0,
        service: { default: 1, flex: 0, scale: 0, priority: 1, fast: 0, ultrafast: 0, auto: 0 },
        ...(comparison === "unpriced" ? {} : { referenceNanoUsd: comparison === "badPrice" ? "01" : "1311" }),
        ...(windows ? { referenceWindows: [
          { requests: 1, referenceNanoUsd: "1060" },
          {
            requests: 1, referenceNanoUsd: comparison === "badWindows" ? "250" : "251",
            ...(comparison === "unused" ? { afterUnusedRefresh: true as const } : {}),
            ...(comparison === "handover" ? { afterIssuerChange: true as const } : {}),
            ...(comparison === "chain" ? { afterUnusedRefresh: true as const, issuerChanges: 2 } : {}),
          },
        ] } : {}),
      };
    }
    if (comparison === "overlap" && items[0].gatewayUsage.responsesComparison) {
      Object.assign(items[0].gatewayUsage.responsesComparison, impossible);
    }
    const writes = query.get("responsesCache");
    if (!claude && request.provider === "codex" && writes) {
      items[0].gatewayUsage.responsesCache = writes === "unknown"
        ? { tokens: 23, ttl30mTokens: null, ttl12hTokens: null }
        : { tokens: 23, ttl30mTokens: 18, ttl12hTokens: writes === "invalid" ? 6 : 5 };
    }
    if (items[2]) items[2].gatewayUsage = {
      requests: 3, measured: 2, inputTokens: null, outputTokens: null, cacheRead: null, cacheWrite: null, reasoning: null,
    };
    if (query.get("responseWindowBatch") === "1" && estimate === "chain" && !comparison
      && items[0].gatewayUsage.responsesEstimate && items[5]) {
      const { responsesEstimate: provisional, ...meter } = items[0].gatewayUsage;
      const service = meter.responsesService;
      // Keep the provisional first turn. The two complete signed turns have
      // opposite one-nanodollar differences. The last has an extra log row.
      items[2].settledNano = "1312";
      items[2].invoice = { revision: "2", meteredAtMs: Date.UTC(2025, 0, 3),
        currency: "EUR", totalNano: "1200", budgetNano: "1312" };
      items[2].gatewayUsage = { ...meter, responsesComparison: {
        agree: 2, different: 0, partial: 0, service, referenceNanoUsd: "1311", referenceWindows: [
          { requests: 1, referenceNanoUsd: "1060" },
          { requests: 1, referenceNanoUsd: "251", afterIssuerChange: true },
        ],
      } };
      const tiers = { default: 2, priority: 1, flex: 0, scale: 0, fast: 0, ultrafast: 0, auto: 0 };
      items[4].settledNano = "799";
      items[4].records = 3;
      items[4].invoice = { revision: "1", meteredAtMs: Date.UTC(2025, 0, 5),
        currency: "USD", totalNano: "799", budgetNano: "799" };
      items[4].gatewayUsage = { ...meter, requests: 3, measured: 3, responsesService: tiers, responsesComparison: {
        agree: 3, different: 0, partial: 0, service: tiers, referenceNanoUsd: "800", referenceWindows: [
          { requests: 1, referenceNanoUsd: "500" },
          { requests: 1, referenceNanoUsd: "100", issuerChanges: 1 },
          { requests: 1, referenceNanoUsd: "200", afterUnusedRefresh: true, issuerChanges: 1 },
        ],
      } };
      items[5].records = 3;
      items[5].invoice = { revision: "1", meteredAtMs: Date.UTC(2025, 0, 6),
        currency: "USD", totalNano: "8000000", budgetNano: "8000000" };
      items[5].gatewayUsage = { ...meter, responsesComparison: {
        agree: 2, different: 0, partial: 0, service, referenceNanoUsd: provisional.referenceNanoUsd,
        referenceWindows: [
          { requests: 1, referenceNanoUsd: provisional.referenceNanoUsd },
          { requests: 1, referenceNanoUsd: "0", afterUnusedRefresh: true },
        ],
      } };
    }
  }
  // The successor sees a new signed debit on page one. Page two wrongly
  // loses a statement already disclosed under the previous credential.
  if (request.provider === "codex" && query.get("fleetFixture") === "account-rotation"
    && query.get("evidenceOrigin") === "missingStatement" && query.get("responseComparison") === "higher"
    && selected.slotRef !== sample.items[0].slotRef && selected.accountAlias === sample.items[0].accountAlias) {
    const first = items[0];
    if (!offset && first?.settledNano) first.invoice = {
      revision: "1", meteredAtMs: Date.UTC(2025, 0, 1), currency: "USD",
      totalNano: first.settledNano, budgetNano: first.settledNano,
    };
    if (offset === 8 && first) first.invoice = null;
  }
  return {
    generation: sample.generation, provider: request.provider as Provider, slotRef: selected.slotRef,
    review: sample.review, accountAlias: selected.accountAlias, total, offset,
    items,
    next: offset + items.length >= total ? null : {
      offset: offset + 8, checkpoint: checkpoint(offset === 16 && pages === "cursor" ? 8 : offset + 8),
    },
  };
}
