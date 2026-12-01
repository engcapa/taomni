import { useEffect, useRef, useState } from "react";
import { normalizePreferences, type CalculatorApi } from "./calculatorApi";
import { defaultOptions, type CalculatorOptions } from "./numbers";

export function useCalculatorPreferences(api: CalculatorApi) {
  const [options, setOptions] = useState<CalculatorOptions>(defaultOptions);
  const [error, setError] = useState<"read" | "write" | null>(null);
  const [saving, setSaving] = useState(false);
  const revision = useRef(0);
  const pending = useRef<Promise<void>>(Promise.resolve());
  useEffect(() => {
    const controller = new AbortController();
    const started = revision.current;
    void api.invoke("calculator/preferences/read", undefined, { signal: controller.signal }).then((record) => {
      if (!controller.signal.aborted && revision.current === started) setOptions(normalizePreferences(record));
    }).catch(() => { if (!controller.signal.aborted && revision.current === started) setError("read"); });
    return () => controller.abort();
  }, [api]);

  function save(next: CalculatorOptions) {
    const generation = ++revision.current;
    setOptions(next);
    setError(null);
    setSaving(true);
    pending.current = pending.current.catch(() => {}).then(() => api.invoke<void>("calculator/preferences/write", {
      schema: 1, options: next,
    })).catch((reason: unknown) => {
      if (revision.current === generation && (!(reason instanceof DOMException) || reason.name !== "AbortError")) setError("write");
    }).finally(() => {
      if (revision.current === generation) setSaving(false);
    });
  }

  return { options, save, error, saving };
}
