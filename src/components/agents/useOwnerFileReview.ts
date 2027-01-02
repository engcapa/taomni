import { useLayoutEffect, useRef, useState } from "react";
import { useFileChoice } from "./OwnerFileReviewScope";
import type { EndReview, FileAction } from "./ownerFileReviews";
import type { Cell, Owner } from "../../lib/orchestration/localWorkbook";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

type Stage = "choosing" | "input" | "checking" | "review" | "reading" | "visible";
interface Job<F, R> extends Owner {
  controller: AbortController;
  end: EndReview;
  pending?: Promise<void>;
  stage: Stage;
  expires?: number;
  monitor?: number;
  poll?: Promise<void>;
  file?: F;
  receipt?: R;
}

interface FileInfo { review: string; expiresAtMs: number }
interface Source {
  generation: string;
  subscriptionId: string;
  epoch: number;
  disabled: boolean;
}
interface Flow<F, R, Content, Selection extends unknown[]> {
  capability: FileAction;
  choose: (job: Owner) => Promise<F | null>;
  clear: (job: Owner, review?: string) => Promise<void>;
  check: (job: Owner, file: F, decision?: R, shown?: boolean) => Promise<void>;
  review: (job: Owner, file: F, ...selection: Selection) => Promise<R>;
  read: (job: Owner, file: F, decision: R, signal: AbortSignal) => Promise<Content>;
}
type Reason = "failed" | "expired" | "cancelled";

// Desktop-only file readers bind every asynchronous continuation and
// dialog to one main renderer, one Vault epoch and one live subscription.
export function useOwnerFileReview<
  F extends FileInfo, R, Content = Cell[], Selection extends unknown[] = [index: number, range: string],
>(
  { generation, subscriptionId, epoch, disabled }: Source,
  flow: Flow<F, R, Content, Selection>,
  resetFields: () => void,
  confirm: (file: F, decision: R, signal: AbortSignal) => Promise<boolean>,
) {
  const [stage, setStage] = useState<Stage>();
  const [file, setFile] = useState<F>();
  const [output, setOutput] = useState<{ cells: Content; review: R }>();
  const [notice, setNotice] = useState<Reason>();
  const active = useRef<Job<F, R> | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const selector = useRef<HTMLSelectElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const action = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const back = useRef(false);
  const { reserve, picker } = useFileChoice(flow.capability, disabled || !!stage);

  function track<T>(job: Job<F, R>, request: Promise<T>) {
    const pending = request.then(() => undefined, () => undefined);
    job.pending = pending;
    void pending.then(() => { if (job.pending === pending) job.pending = undefined; });
    return request;
  }

  function permitted() {
    const owner = fleet.getState();
    const v = vault.getState();
    return !document.hidden && v.state === "unlocked" && !v.requiresUnlock && !v.transitionPending && v.securityEpoch === epoch
      && owner.connected && !owner.loading && owner.generation === generation && owner.windowLabel === "main"
      && owner.subscriptionId === subscriptionId && owner.capabilities.includes(flow.capability);
  }

  function live(job: Job<F, R>) {
    return active.current === job && !job.controller.signal.aborted && permitted();
  }

  function cancel() {
    const job = active.current;
    active.current = undefined;
    if (!job) return;
    window.clearTimeout(job.expires);
    window.clearTimeout(job.monitor);
    job.controller.abort();
    const { generation, subscriptionId, context } = job;
    job.end({
      owner: { generation, subscriptionId, context }, review: job.file?.review, clear: flow.clear,
    }, job.pending, job.stage === "choosing");
  }

  function reset(reason?: Reason) {
    cancel();
    back.current = true;
    setFile(undefined);
    resetFields();
    setStage(undefined);
    setOutput(undefined);
    setNotice(reason);
  }

  // A hidden document or transient ownership change invalidates the
  // context even if the next React render sees the same permissions.
  // Each panel is keyed by generation, subscription and Vault epoch.
  useLayoutEffect(() => {
    const withdraw = () => {
      if (!active.current) return;
      reset("cancelled");
      back.current = false;
    };
    const verify = () => {
      if (active.current && !permitted()) withdraw();
    };
    const stopFleet = fleet.subscribe(verify);
    const stopVault = vault.subscribe(verify);
    document.addEventListener("visibilitychange", verify);
    window.addEventListener("pagehide", withdraw);
    return () => {
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", verify);
      window.removeEventListener("pagehide", withdraw);
      cancel();
    };
  }, [generation, subscriptionId, epoch, flow.capability]);
  useLayoutEffect(() => {
    if (stage === "input") (selector.current ?? field.current ?? action.current)?.focus();
    if (stage === "reading") stop.current?.focus();
    if (stage === "visible") clear.current?.focus();
    if (!stage && back.current && !disabled) {
      back.current = false;
      open.current?.focus();
    }
  }, [stage, notice, disabled]);

  function rejected(job: Job<F, R>) {
    if (live(job)) reset(job.file && Date.now() >= job.file.expiresAtMs ? "expired" : "failed");
  }

  function observe(job: Job<F, R>, item: F) {
    const expected = job.stage;
    job.monitor = window.setTimeout(async () => {
      if (!live(job) || job.stage !== expected) return;
      try {
        job.poll = track(job, flow.check(job, item, job.receipt, expected === "visible"));
        await job.poll;
        if (live(job) && job.stage === expected) observe(job, item);
      } catch {
        rejected(job);
      } finally {
        job.poll = undefined;
      }
    }, 2000);
  }

  async function pause(job: Job<F, R>, stage: "reading" | "checking") {
    window.clearTimeout(job.monitor);
    job.stage = stage;
    setStage(stage);
    if (job.poll) await job.poll;
    return live(job);
  }

  async function choose() {
    if (active.current || disabled || !permitted()) return;
    const context = crypto.randomUUID();
    const end = reserve(flow.capability, () => (clear.current ?? stop.current)?.focus());
    if (!end) return;
    const job: Job<F, R> = {
      generation, subscriptionId, context, end, controller: new AbortController(), stage: "choosing",
    };
    active.current = job;
    setNotice(undefined);
    setStage(job.stage);
    job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, 120000);
    try {
      const item = await track(job, flow.choose(job));
      if (!live(job)) {
        void flow.clear(job, item?.review).catch(() => undefined);
        return;
      }
      if (!item) return reset("cancelled");
      window.clearTimeout(job.expires);
      job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, Math.max(0, item.expiresAtMs - Date.now()));
      job.file = item;
      job.stage = "input";
      setFile(item);
      setStage(job.stage);
      observe(job, item);
    } catch {
      rejected(job);
    }
  }

  async function review(...selection: Selection) {
    const job = active.current;
    if (!job || job.stage !== "input" || !job.file || !live(job) || disabled) return;
    const item = job.file;
    try {
      if (!(await pause(job, "checking"))) return;
      const decision = await track(job, flow.review(job, item, ...selection));
      if (!live(job)) return;
      job.receipt = decision;
      job.stage = "review";
      setStage(job.stage);
      observe(job, item);
      const agreed = await confirm(item, decision, job.controller.signal);
      if (!live(job)) return;
      if (!agreed) return reset("cancelled");
      if (!(await pause(job, "reading"))) return;
      const cells = await track(job, flow.read(job, item, decision, job.controller.signal));
      if (!live(job)) return;
      if (Date.now() >= item.expiresAtMs) return reset("expired");
      job.stage = "visible";
      setOutput({ review: decision, cells });
      setStage(job.stage);
      observe(job, item);
    } catch {
      rejected(job);
    }
  }

  return { stage, file, output, notice, open, selector, field, action, stop, clear, picker, choose, reset, review };
}
