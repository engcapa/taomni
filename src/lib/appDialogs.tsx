import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import {
  AlertDialog,
  ChoiceDialog,
  ConfirmDialog,
  TextInputDialog,
  type ChoiceDialogOptions,
  type ChoiceDialogValue,
  type ConfirmDialogOptions,
  type TextInputDialogOptions,
} from "../components/sidebar/ConfirmDialog";

export type AppConfirmDialogOptions = ConfirmDialogOptions & {
  /** Withdraw this specific review on owner change, including while queued. */
  signal?: AbortSignal;
};
export type AppPromptDialogOptions = TextInputDialogOptions;
export type AppChoiceDialogOptions = ChoiceDialogOptions;

export interface AppAlertDialogOptions {
  title?: string;
  message: string;
  okLabel?: string;
  /** Visual cue for success / error notices (e.g. session Test connection). */
  tone?: "default" | "success" | "error";
}

type DialogValue = boolean | string | ChoiceDialogValue | undefined;

type PendingAppDialog = { withdraw?: () => void } & (
  | ({ id: number; kind: "confirm"; resolve: (value: DialogValue) => void } & AppConfirmDialogOptions)
  | ({ id: number; kind: "prompt"; resolve: (value: DialogValue) => void } & AppPromptDialogOptions)
  | ({ id: number; kind: "choice"; resolve: (value: DialogValue) => void } & AppChoiceDialogOptions)
  | ({ id: number; kind: "alert"; resolve: (value: DialogValue) => void } & AppAlertDialogOptions));

export interface AppDialogsApi {
  confirm: (options: AppConfirmDialogOptions) => Promise<boolean>;
  prompt: (options: AppPromptDialogOptions) => Promise<string | null>;
  choice: (options: AppChoiceDialogOptions) => Promise<ChoiceDialogValue>;
  alert: (options: AppAlertDialogOptions) => Promise<void>;
}

let nextDialogId = 1;
let appDialogHost: ((request: PendingAppDialog) => void) | null = null;
const queuedBeforeHost: PendingAppDialog[] = [];

function enqueueDialog<T extends DialogValue>(
  request: Omit<PendingAppDialog, "id" | "resolve">,
  signal?: AbortSignal,
): Promise<T> {
  return new Promise<T>((resolve) => {
    const pending = {
      ...request,
      id: nextDialogId++,
      resolve: resolve as (value: DialogValue) => void,
    } as PendingAppDialog;
    if (signal) {
      const withdraw = () => {
        const index = queuedBeforeHost.indexOf(pending);
        if (index >= 0) queuedBeforeHost.splice(index, 1);
        pending.withdraw?.();
        pending.resolve(false);
      };
      pending.resolve = (value) => {
        signal.removeEventListener("abort", withdraw);
        pending.withdraw = undefined;
        resolve((signal.aborted ? false : value) as T);
      };
      signal.addEventListener("abort", withdraw, { once: true });
    }
    if (appDialogHost) {
      appDialogHost(pending);
    } else {
      queuedBeforeHost.push(pending);
    }
  });
}

export function confirmAppDialog(options: AppConfirmDialogOptions): Promise<boolean> {
  const { signal, ...dialog } = options;
  if (signal?.aborted) return Promise.resolve(false);
  if (!signal && typeof window !== "undefined" && typeof (window as unknown as { __seeded_confirm?: boolean }).__seeded_confirm === "boolean") {
    return Promise.resolve((window as unknown as { __seeded_confirm?: boolean }).__seeded_confirm!);
  }
  return enqueueDialog<boolean>({ kind: "confirm", ...dialog }, signal);
}

export function promptAppDialog(options: AppPromptDialogOptions): Promise<string | null> {
  const win = typeof window !== "undefined" ? (window as unknown as { __seeded_prompts?: string[] }) : undefined;
  if (win && Array.isArray(win.__seeded_prompts) && win.__seeded_prompts.length > 0) {
    return Promise.resolve(win.__seeded_prompts.shift() ?? null);
  }
  return enqueueDialog<string | null>({ kind: "prompt", ...options });
}

export function choiceAppDialog(options: AppChoiceDialogOptions): Promise<ChoiceDialogValue> {
  return enqueueDialog<ChoiceDialogValue>({ kind: "choice", ...options });
}

export async function alertAppDialog(options: AppAlertDialogOptions): Promise<void> {
  await enqueueDialog<undefined>({ kind: "alert", ...options });
}

/**
 * Best-effort stringify for invoke / thrown errors so Test-connection dialogs
 * surface the full payload instead of a clipped footer line or `[object Object]`.
 */
export function formatUnknownError(err: unknown): string {
  if (err == null) return "";
  if (typeof err === "string") return err;
  if (err instanceof Error) {
    const parts: string[] = [];
    if (err.message) parts.push(err.message);
    else if (err.name) parts.push(err.name);
    if (err.cause !== undefined && err.cause !== null) {
      const causeText = formatUnknownError(err.cause);
      if (causeText) parts.push(`Cause: ${causeText}`);
    }
    return parts.join("\n") || String(err);
  }
  if (typeof err === "object") {
    const record = err as Record<string, unknown>;
    if (typeof record.message === "string" && record.message.trim()) {
      return record.message;
    }
    try {
      return JSON.stringify(err, null, 2);
    } catch {
      return String(err);
    }
  }
  return String(err);
}

const AppDialogsContext = createContext<AppDialogsApi>({
  confirm: confirmAppDialog,
  prompt: promptAppDialog,
  choice: choiceAppDialog,
  alert: alertAppDialog,
});

export function useAppDialogs(): AppDialogsApi {
  return useContext(AppDialogsContext);
}

export function AppDialogProvider({ children }: { children: ReactNode }) {
  const [queue, setQueue] = useState<PendingAppDialog[]>([]);

  const enqueue = useCallback((request: PendingAppDialog) => {
    request.withdraw = () => setQueue((current) => current.filter((entry) => entry.id !== request.id));
    setQueue((current) => current.concat(request));
  }, []);

  useEffect(() => {
    appDialogHost = enqueue;
    if (queuedBeforeHost.length > 0) {
      const queued = queuedBeforeHost.splice(0);
      queued.forEach(enqueue);
    }
    return () => {
      if (appDialogHost === enqueue) {
        appDialogHost = null;
      }
    };
  }, [enqueue]);

  const resolveDialog = useCallback((dialog: PendingAppDialog, value: DialogValue) => {
    dialog.resolve(value);
    setQueue((current) => current.filter((entry) => entry.id !== dialog.id));
  }, []);

  const api = useMemo<AppDialogsApi>(
    () => ({
      confirm: confirmAppDialog,
      prompt: promptAppDialog,
      choice: choiceAppDialog,
      alert: alertAppDialog,
    }),
    [],
  );

  const active = queue[0] ?? null;

  return (
    <AppDialogsContext.Provider value={api}>
      {children}
      {active?.kind === "confirm" && (
        <ConfirmDialog
          key={active.id}
          title={active.title}
          message={active.message}
          confirmLabel={active.confirmLabel}
          cancelLabel={active.cancelLabel}
          danger={active.danger}
          onCancel={() => resolveDialog(active, false)}
          onConfirm={() => resolveDialog(active, true)}
        />
      )}
      {active?.kind === "prompt" && (
        <TextInputDialog
          key={active.id}
          title={active.title}
          label={active.label}
          initialValue={active.initialValue}
          placeholder={active.placeholder}
          allowEmpty={active.allowEmpty}
          confirmLabel={active.confirmLabel}
          cancelLabel={active.cancelLabel}
          onCancel={() => resolveDialog(active, null)}
          onConfirm={(value) => resolveDialog(active, value)}
        />
      )}
      {active?.kind === "choice" && (
        <ChoiceDialog
          key={active.id}
          title={active.title}
          message={active.message}
          primaryLabel={active.primaryLabel}
          secondaryLabel={active.secondaryLabel}
          cancelLabel={active.cancelLabel}
          danger={active.danger}
          onCancel={() => resolveDialog(active, null)}
          onPrimary={() => resolveDialog(active, "primary")}
          onSecondary={() => resolveDialog(active, "secondary")}
        />
      )}
      {active?.kind === "alert" && (
        <AlertDialog
          key={active.id}
          title={active.title}
          message={active.message}
          okLabel={active.okLabel}
          tone={active.tone}
          onClose={() => resolveDialog(active, undefined)}
        />
      )}
    </AppDialogsContext.Provider>
  );
}
