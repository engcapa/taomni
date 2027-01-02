// The renderer's separate OFS or REF presentation is bounded by its original request and
// exact returned inspection. Core independently enforces its own authority.
const lifetime = 60000;

export interface OfsReviewClock {
  review?: string;
  wallSeen: number;
  monoSeen: number;
  wallDeadline: number;
  monoDeadline: number;
  expired: boolean;
}

export function beginOfsReviewClock(): OfsReviewClock {
  const wallSeen = Date.now();
  const monoSeen = performance.now();
  return { wallSeen, monoSeen, wallDeadline: wallSeen + lifetime, monoDeadline: monoSeen + lifetime, expired: false };
}

function observe(clock: OfsReviewClock) {
  const wall = Date.now();
  const mono = performance.now();
  // A previously observed expiration or clock regression never becomes
  // a valid approval again, even if a later render sees the old time.
  if (clock.expired || !Number.isFinite(wall) || !Number.isFinite(mono)
    || wall < clock.wallSeen || mono < clock.monoSeen) {
    clock.expired = true;
    return 0;
  }
  clock.wallSeen = wall;
  clock.monoSeen = mono;
  clock.monoDeadline = Math.min(clock.monoDeadline, mono + clock.wallDeadline - wall);
  const remaining = Math.min(clock.wallDeadline - wall, clock.monoDeadline - mono);
  if (!Number.isFinite(remaining) || remaining <= 0) {
    clock.expired = true;
    return 0;
  }
  return remaining;
}

export function bindOfsReviewClock(clock: OfsReviewClock, review: string, expiresAtMs: number) {
  if (clock.review !== undefined || !Number.isFinite(expiresAtMs)) return false;
  clock.review = review;
  clock.wallDeadline = Math.min(clock.wallDeadline, expiresAtMs);
  return observe(clock) > 0;
}

export function remainingOfsReview(clock: OfsReviewClock | undefined, review: string) {
  return clock?.review === review ? observe(clock) : 0;
}
