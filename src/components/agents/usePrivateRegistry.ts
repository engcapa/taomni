import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { fields } from "../../lib/orchestration/workerOperation";
import { PLUGIN_REGISTRY_CHANGED, subscribePluginRegistryChanges } from "../../lib/pluginRegistryEvents";
import { isTauriRuntime } from "../../lib/runtime";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

interface Availability {
  module: string;
  generation: string;
  subscriptionId: string;
  enabled: boolean;
  draft: boolean;
  calendar: boolean;
  region?: true;
}

export function usePrivateRegistry(module: "mail" | "screenshot" | "ai-voice-local", unlocked: boolean, dismiss: () => void) {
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
    let revision = 0;
    let unlisten: (() => void) | undefined;
    const invalidate = (slug?: string | null) => {
      if (!active || (slug && slug !== module)) return;
      // The notification can only withdraw a capability. Loading the
      // affected module must not replace every other owner's subscription.
      const request = ++revision;
      dismissRef.current();
      const owner = fleet.getState();
      if (owner.windowLabel !== "main" || !owner.connected || !owner.subscriptionId) return;
      const hide = module === "mail" ? ["personal.mail", "personal.draft", "personal.calendar"]
        : module === "ai-voice-local" ? ["voice.ownerTranscribe"] : ["ocr.recognize", "capture.screenshot"];
      fleet.setState({ capabilities: owner.capabilities.filter((name) => !hide.includes(name)) });
      if (owner.loading) {
        // Supersede any full snapshot taken before the notification.
        void owner.refresh();
        return;
      }
      const epoch = vault.getState().securityEpoch;
      const { subscriptionId, generation } = owner;
      void invoke<Availability>("orchestration_private_availability", { module, generation, subscriptionId })
        .then((reply) => {
          const state = fleet.getState();
          const auth = vault.getState();
          if (!active || request !== revision || state.windowLabel !== "main" || !state.connected || state.loading
            || state.generation !== generation || state.subscriptionId !== subscriptionId
            || auth.state !== "unlocked" || auth.transitionPending || auth.requiresUnlock || auth.securityEpoch !== epoch
            || !fields(reply, module === "screenshot" && reply?.region === true ? 7 : 6)
            || reply.generation !== generation || reply.subscriptionId !== subscriptionId
            || reply.module !== module || reply.enabled !== true || typeof reply.draft !== "boolean"
            || typeof reply.calendar !== "boolean" || (module !== "mail" && (reply.draft || reply.calendar))) return;
          const next = state.capabilities.filter((name) => !hide.includes(name));
          next.push(hide[0]);
          if (module === "screenshot" && reply.region === true) next.push("capture.screenshot");
          if (reply.draft) next.push("personal.draft");
          if (reply.calendar) next.push("personal.calendar");
          fleet.setState({ capabilities: next });
        }).catch(() => {});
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
