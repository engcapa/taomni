// Core issues both a copy inspection and a receipt inspection for 60s.
// Reading, re-opening and approving keep the original deadline.
import { time } from "./workerOperation";

interface Timed { expiresAtMs: number }

export function stageIssued(ticket: Timed) {
  return ticket.expiresAtMs - 60_000;
}

export function withinStageWindow(ticket: Timed, at: number) {
  return time(at) && time(ticket.expiresAtMs) && at >= stageIssued(ticket) && at < ticket.expiresAtMs;
}

export function stageTimeValid(ticket: Timed) {
  return withinStageWindow(ticket, Date.now());
}
