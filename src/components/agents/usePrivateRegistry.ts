import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { PLUGIN_REGISTRY_CHANGED, subscribePluginRegistryChanges } from "../../lib/pluginRegistryEvents";
import { isTauriRuntime } from "../../lib/runtime";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";

export function usePrivateRegistry(module: "mail" | "screenshot", unlocked: boolean, dismiss: () => void) {
  const [tracking, setTracking] = useState(!isTauriRuntime());
  const dismissRef = useRef(dismiss);
  const previous = useRef(unlocked);
  useLayoutEffect(() => { dismissRef.current = dismiss; }, [dismiss]);
  useEffect(() => {
    const wasUnlocked = previous.current;
    previous.current = unlocked;
    if (!wasUnlocked && unlocked && fleet.getState().windowLabel === "main") void fleet.getState().refresh();
  }, [unlocked]);
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    const invalidate = (slug?: string | null) => {
      if (!active || (slug && slug !== module)) return;
      // Registry messages are revocations only. Reload the owner's own
      // projection even when the message claims a module is now available.
      dismissRef.current();
      const owner = fleet.getState();
      if (owner.windowLabel === "main" && owner.connected) {
        const hide = module === "mail" ? ["personal.mail", "personal.draft"] : ["ocr.recognize"];
        fleet.setState({ capabilities: owner.capabilities.filter((name) => !hide.includes(name)) });
        void owner.refresh();
      }
    };
    const unsubscribe = subscribePluginRegistryChanges(invalidate);
    if (isTauriRuntime()) {
      void listen<{ slug?: string | null }>(PLUGIN_REGISTRY_CHANGED, ({ payload }) => invalidate(payload?.slug))
        .then((stop) => {
          if (!active) return stop();
          unlisten = stop;
          setTracking(true);
          invalidate();
        }).catch(() => { if (active) setTracking(false); });
    }
    return () => { active = false; unlisten?.(); unsubscribe(); };
  }, [module]);
  return tracking;
}
