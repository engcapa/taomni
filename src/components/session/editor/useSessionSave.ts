import { useRef, useState } from "react";
import type { SessionConfig } from "../../../lib/ipc";
import { useSessionStore } from "../../../stores/sessionStore";
import { useViewerLabels } from "../../viewer/viewerLabels";
import { createHandleSave, type HandleSaveContext } from "./persistenceActions";

export type CreateIntent = "save" | "main" | "detached";
export type CreatedSessionHandler = (saved: SessionConfig, request: {
  requestId: string;
  placement: Exclude<CreateIntent, "save">;
}) => void;

interface Submission {
  config: SessionConfig;
  intent: CreateIntent;
  committed: boolean;
}

/** Retain the exact serialized request across reconciliation. A confirmed
 * write must never repeat validation, credential submission or persistence. */
export function useSessionSave(context: HandleSaveContext, onCreated?: CreatedSessionHandler) {
  const label = useViewerLabels();
  const pending = useRef(false);
  const [busy, setBusy] = useState<CreateIntent>();
  const [recovery, setRecovery] = useState<Submission>();
  const createId = useRef<string | undefined>(undefined);

  async function run(intent: CreateIntent = "save") {
    if (pending.current) return;
    pending.current = true;
    setBusy(recovery?.intent ?? intent);
    const completion: { result?: Submission } = {};
    const redact = (message: string) => {
      const { networkSettings, oss } = context;
      const secrets = [
        context.password, context.mailSmtpPassword, context.mailOauthClientSecret,
        networkSettings.proxyPass, networkSettings.jumpPassword, oss.secretAccessKey,
        oss.sessionToken, oss.sasToken, oss.accountKey, oss.connectionString, oss.azureBearerToken,
      ];
      if (!message || secrets.some((secret) => secret && message.includes(secret))
        || /vault:|(?:password|token|secret)\s*[=:]/i.test(message)) {
        return label("未能保存会话，请检查设置后重试。", "Could not save the session. Check the settings and retry.");
      }
      return message;
    };
    async function commit(submission: Submission, retry: boolean) {
      const { config } = submission;
      let failure: unknown;
      try {
        if (!retry) {
          await context.addSession(config, () => { submission.committed = true; });
        } else {
          await useSessionStore.getState().refreshAddedSession(config.id);
        }
      } catch (error) {
        failure = error;
        if (!submission.committed && !retry) {
          // A transport failure may occur after the backend committed.
          try {
            await useSessionStore.getState().refreshAddedSession(config.id);
          } catch {
            setRecovery(submission);
            context.setSaveError(label("无法确认保存结果，请重试读取。", "Save status unknown. Retry reading the session."));
            return;
          }
        } else {
          setRecovery(submission);
          context.setSaveError(submission.committed
            ? label("已保存，刷新失败。请重试刷新。", "Saved, but refresh failed. Retry the refresh.")
            : label("无法确认保存结果，请重试读取。", "Save status unknown. Retry reading the session."));
          return;
        }
      }
      const saved = useSessionStore.getState().sessions.find((item) => item.id === config.id);
      if (!submission.committed && !saved) {
        setRecovery(undefined);
        const message = failure instanceof Error ? failure.message : "";
        context.setSaveError(redact(message));
        return;
      }
      if ((!submission.committed || submission.intent !== "save" || retry) && (!saved || !sameSession(saved, config))) {
        setRecovery(submission);
        context.setSaveError(label("无法核对已保存的会话，请重试刷新。", "Could not verify the saved session. Retry the refresh."));
        return;
      }
      completion.result = { ...submission, config: saved ?? config };
    }

    try {
      if (recovery) {
        await commit(recovery, true);
      } else {
        await createHandleSave({
          ...context,
          setSaveError(message) {
            context.setSaveError(typeof message === "string" ? redact(message) : message);
          },
          buildConfig(overrides) {
            const config = context.buildConfig(overrides);
            if (!context.isEdit) config.id = createId.current ??= config.id;
            return config;
          },
          persistNew: (config) => commit({ config, intent, committed: false }, false),
        })();
      }
    } finally {
      pending.current = false;
      setBusy(undefined);
    }
    const { result } = completion;
    if (result) {
      context.onClose();
      if (result.intent !== "save") {
        onCreated?.(result.config, { requestId: crypto.randomUUID(), placement: result.intent });
      }
    }
  }
  return { run, busy, recovering: !!recovery, locked: () => pending.current };
}

function sameSession(saved: SessionConfig, expected: SessionConfig) {
  return saved.session_type === expected.session_type && saved.name === expected.name
    && saved.group_path === expected.group_path && saved.host === expected.host && saved.port === expected.port
    && saved.username === expected.username && saved.options_json === expected.options_json
    && JSON.stringify(saved.auth_method) === JSON.stringify(expected.auth_method);
}
