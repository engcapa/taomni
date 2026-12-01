import { useEffect, useRef, useState } from "react";
import type { CalculatorApi } from "./calculatorApi";
import { bundledRates, validateRateSnapshot } from "./rates";

export type RateProgress = {
  phase: "connecting" | "downloading" | "verifying" | "completed" | "cancelled" | "failed";
  downloaded: number;
  total?: number | null;
  error?: string | null;
  revision: number;
};

export function isRateUpdateActive(progress: RateProgress | null): boolean {
  return progress?.phase === "connecting" || progress?.phase === "downloading" || progress?.phase === "verifying";
}

export function useRateUpdates(api: CalculatorApi, dialogOpen: boolean, active: boolean) {
  const [snapshot, setSnapshot] = useState(bundledRates);
  const [progress, setProgress] = useState<RateProgress | null>(null);
  const [error, setError] = useState("");
  const [acting, setActing] = useState(false);
  const action = useRef<AbortController | null>(null);
  const refreshRevision = useRef<number | null>(null);
  const busy = isRateUpdateActive(progress);
  const watching = busy || dialogOpen;

  async function readSnapshot(signal: AbortSignal) {
    const snapshot = validateRateSnapshot(await api.invoke("calculator/rates/read", undefined, { signal }));
    if (snapshot && !signal.aborted) setSnapshot((saved) => snapshot.date >= saved.date ? snapshot : saved);
  }

  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    void readSnapshot(controller.signal).catch(() => undefined);
    return () => controller.abort();
  }, [api, active]);

  useEffect(() => {
    if (!api.calculatorRateUpdates) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        if (action.current) return;
        const next = await api.invoke<RateProgress | null>("calculator/rates/status", undefined, { signal: controller.signal });
        if (controller.signal.aborted || action.current) return;
        if (next?.phase !== "completed") refreshRevision.current = null;
        else if (refreshRevision.current !== next.revision) {
          await readSnapshot(controller.signal);
          if (controller.signal.aborted || action.current) return;
          refreshRevision.current = next.revision;
        }
        setProgress(next);
      } catch (reason) {
        if (!controller.signal.aborted && !action.current) setError(String(reason));
      } finally {
        if (!controller.signal.aborted && watching) timer = setTimeout(poll, 450);
      }
    }
    void poll();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [api, watching, acting]);

  useEffect(() => () => action.current?.abort(), [api]);

  async function run(command: "start" | "cancel") {
    if (action.current) return;
    const controller = new AbortController();
    action.current = controller;
    setActing(true);
    setError("");
    try {
      const next = await api.invoke<RateProgress>("calculator/rates/" + command, undefined, { signal: controller.signal });
      if (controller.signal.aborted) return;
      refreshRevision.current = null;
      setProgress(next);
    } catch (reason) {
      if (!controller.signal.aborted) setError(String(reason));
    } finally {
      if (action.current === controller) action.current = null;
      if (!controller.signal.aborted) setActing(false);
    }
  }

  return { snapshot, progress, busy, acting, error, run };
}
