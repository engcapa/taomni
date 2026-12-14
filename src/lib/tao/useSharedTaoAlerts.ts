import { useEffect, useMemo } from "react";
import { useNotesStore } from "../../stores/notesStore";
import { useTaoAlertStore } from "../../stores/taoAlertStore";
import { buildTaoAlerts, type TaoAlert } from "./taoAlerts";

let subscriberCount = 0;
let stopNotesSubscription: (() => void) | null = null;
let stopAlertSubscription: (() => void) | null = null;
let lastNoteAlerts: ReturnType<typeof useNotesStore.getState>["alerts"] | null = null;
let lastAiDone: TaoAlert[] | null = null;
let lastMailNew: TaoAlert[] | null = null;

function syncAlertHistorySnapshot(): void {
  const noteAlerts = useNotesStore.getState().alerts;
  const { aiDone, mailNew, recordHistory } = useTaoAlertStore.getState();
  if (noteAlerts === lastNoteAlerts && aiDone === lastAiDone && mailNew === lastMailNew) {
    return;
  }
  lastNoteAlerts = noteAlerts;
  lastAiDone = aiDone;
  lastMailNew = mailNew;
  const alerts = buildTaoAlerts(noteAlerts, aiDone, mailNew);
  recordHistory(alerts);
}

function retainSharedAlertHistorySync(): () => void {
  subscriberCount += 1;
  if (subscriberCount === 1) {
    lastNoteAlerts = null;
    lastAiDone = null;
    lastMailNew = null;
    syncAlertHistorySnapshot();
    stopNotesSubscription = useNotesStore.subscribe((state, prev) => {
      if (state.alerts !== prev.alerts) syncAlertHistorySnapshot();
    });
    stopAlertSubscription = useTaoAlertStore.subscribe((state, prev) => {
      if (state.aiDone !== prev.aiDone || state.mailNew !== prev.mailNew) {
        syncAlertHistorySnapshot();
      }
    });
  }
  return () => {
    subscriberCount = Math.max(0, subscriberCount - 1);
    if (subscriberCount === 0) {
      stopNotesSubscription?.();
      stopNotesSubscription = null;
      stopAlertSubscription?.();
      stopAlertSubscription = null;
      lastNoteAlerts = null;
      lastAiDone = null;
      lastMailNew = null;
    }
  };
}

export function useSharedTaoAlerts(): { taoAlerts: TaoAlert[]; alertBadgeCount: number } {
  const noteAlerts = useNotesStore((s) => s.alerts);
  const aiDoneAlerts = useTaoAlertStore((s) => s.aiDone);
  const mailNewAlerts = useTaoAlertStore((s) => s.mailNew);

  useEffect(() => retainSharedAlertHistorySync(), []);

  const taoAlerts = useMemo(
    () => buildTaoAlerts(noteAlerts, aiDoneAlerts, mailNewAlerts),
    [noteAlerts, aiDoneAlerts, mailNewAlerts],
  );
  const alertBadgeCount = useMemo(
    () => taoAlerts.reduce((sum, alert) => sum + (alert.count ?? 1), 0),
    [taoAlerts],
  );
  return { taoAlerts, alertBadgeCount };
}
