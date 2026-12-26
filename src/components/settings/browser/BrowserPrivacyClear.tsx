import { useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import {
  categories,
  privacyTargets,
  privacyReview,
  privacyApply,
  type Category,
  type Range,
  type Review,
  type Targets,
  type Outcome,
} from "../../../lib/ipc/browserPrivacy";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
const defaults: Category[] = ["history", "cookies", "cache"];
const ranges: Range[] = ["hour", "day", "week", "month", "all"];
const toggle = <T,>(a: T[], item: T) => (a.includes(item) ? a.filter((v) => v !== item) : [...a, item]);
export function BrowserPrivacyClear() {
  const t = useT(),
    entry = useRef<HTMLButtonElement>(null),
    seq = useRef(0);
  const [open, setOpen] = useState(false),
    [targets, setTargets] = useState<Targets | null>(null),
    [ids, setIds] = useState<string[]>([]),
    [cats, setCats] = useState<Category[]>(defaults),
    [range, setRange] = useState<Range>("hour");
  const [review, setReview] = useState<Review | null>(null),
    [out, setOut] = useState<Outcome | null>(null),
    [wider, setWider] = useState(false),
    [busy, setBusy] = useState(false),
    [err, setErr] = useState(false);
  useEffect(
    () => () => {
      seq.current++;
    },
    [],
  );
  const begin = async () => {
    const n = ++seq.current;
    setOpen(true);
    setErr(false);
    setReview(null);
    setOut(null);
    setTargets(null);
    setWider(false);
    setCats(defaults);
    setRange("hour");
    setBusy(true);
    try {
      const rows = await privacyTargets();
      if (n === seq.current) {
        setTargets(rows);
        setIds([rows.current]);
      }
    } catch {
      if (n === seq.current) setErr(true);
    } finally {
      if (n === seq.current) setBusy(false);
    }
  };
  const close = () => {
    if (busy) return;
    seq.current++;
    setOpen(false);
    entry.current?.focus();
  };
  const plan = async () => {
    if (!targets || busy || !ids.length || !cats.length) return;
    setBusy(true);
    setErr(false);
    setWider(false);
    try {
      setReview(
        await privacyReview({ revision: targets.revision, identities: ids, categories: cats, range }),
      );
    } catch {
      setErr(true);
    } finally {
      setBusy(false);
    }
  };
  const apply = async () => {
    if (!review || busy || (review.broader && !wider)) return;
    setBusy(true);
    setErr(false);
    try {
      const v = await privacyApply(review.token, wider);
      setOut(v);
      setReview(null);
      setWider(false);
    } catch {
      setErr(true);
    } finally {
      setBusy(false);
    }
  };
  const name = (id: string) => targets?.identities.find((v) => v[0] === id)?.[1] ?? id;
  return (
    <>
      <Button ref={entry} data-testid="browser-privacy-open" onClick={() => void begin()}>
        {t("browser.privacyPanel.title")}
      </Button>
      {open && (
        <Modal
          title={t("browser.privacyPanel.title")}
          initialFocus='[data-testid="browser-privacy-cancel"]'
          testId="browser-privacy-dialog"
          onCancel={close}
          footer={
            <>
              <Button data-testid="browser-privacy-cancel" disabled={busy} onClick={close}>
                {t("browser.privacyPanel.close")}
              </Button>
              {!out && !review && targets && (
                <Button
                  data-testid="browser-privacy-review"
                  disabled={busy || !ids.length || !cats.length}
                  onClick={() => void plan()}
                >
                  {t("browser.privacyPanel.review")}
                </Button>
              )}
              {review && (
                <Button
                  data-testid="browser-privacy-apply"
                  disabled={busy || (review.broader && !wider)}
                  onClick={() => void apply()}
                >
                  {t("browser.privacyPanel.confirm")}
                </Button>
              )}
              {out?.retry && !review && (
                <Button
                  data-testid="browser-privacy-retry"
                  disabled={busy}
                  onClick={() => {
                    setReview(out.retry);
                    setOut(null);
                    setWider(false);
                  }}
                >
                  {t("browser.privacyPanel.retry")}
                </Button>
              )}
            </>
          }
        >
          <div className="space-y-3 text-ui-body" aria-busy={busy}>
            <p>{t("browser.privacyPanel.hint")}</p>
            {err && (
              <div role="alert">
                <p>{t("browser.privacyPanel.error")}</p>
                <Button data-testid="browser-privacy-reload" disabled={busy} onClick={() => void begin()}>
                  {t("browser.privacyPanel.restart")}
                </Button>
              </div>
            )}
            {targets && !review && !out && (
              <>
                <fieldset disabled={busy}>
                  <legend>{t("browser.privacyPanel.identities")}</legend>
                  <label className="flex gap-2">
                    <input
                      data-testid="browser-privacy-all-identities"
                      type="checkbox"
                      checked={ids.length === targets.identities.length}
                      onChange={() =>
                        setIds(
                          ids.length === targets.identities.length ? [] : targets.identities.map((v) => v[0]),
                        )
                      }
                    />
                    {t("browser.privacyPanel.allIdentities")}
                  </label>
                  {targets.identities.map(([id, label]) => (
                    <label key={id} className="flex gap-2">
                      <input
                        data-testid="browser-privacy-identity"
                        data-identity={id}
                        type="checkbox"
                        checked={ids.includes(id)}
                        onChange={() => setIds(toggle(ids, id))}
                      />
                      {label}
                    </label>
                  ))}
                </fieldset>
                <label className="flex gap-2">
                  {t("browser.privacyPanel.period")}
                  <select
                    data-testid="browser-privacy-range"
                    className="taomni-input"
                    disabled={busy}
                    value={range}
                    onChange={(e) => setRange(e.target.value as Range)}
                  >
                    {ranges.map((v) => (
                      <option key={v} value={v}>
                        {t(`browser.privacyPanel.ranges.${v}`)}
                      </option>
                    ))}
                  </select>
                </label>
                <fieldset disabled={busy}>
                  <legend>{t("browser.privacyPanel.categories")}</legend>
                  {categories.map((c) => (
                    <label key={c} className="flex gap-2">
                      <input
                        type="checkbox"
                        data-testid="browser-privacy-category"
                        data-category={c}
                        checked={cats.includes(c)}
                        onChange={() => setCats(toggle(cats, c))}
                      />
                      {t(`browser.privacyPanel.kinds.${c}`)}
                    </label>
                  ))}
                </fieldset>
              </>
            )}
            {review && (
              <section
                data-testid="browser-privacy-summary"
                data-count={review.pairs.length}
                aria-live="polite"
              >
                <h3>{t("browser.privacyPanel.review")}</h3>
                <p>
                  {t(`browser.privacyPanel.ranges.${review.range}`)} ·{" "}
                  {new Date(review.until).toLocaleString()}
                </p>
                {Array.from(new Set(review.pairs.map((p) => p.identityId))).map((id) => (
                  <p key={id}>
                    <strong>{name(id)}</strong>:{" "}
                    {review.pairs
                      .filter((p) => p.identityId === id)
                      .map((p) => t(`browser.privacyPanel.kinds.${p.category}`))
                      .join(", ")}
                  </p>
                ))}
                {review.pairs.some((p) => p.category === "cookies" || p.category === "cache") && (
                  <p>{t("browser.privacyPanel.nativeUntil")}</p>
                )}
                {review.broader && (
                  <label className="flex gap-2">
                    <input
                      data-testid="browser-privacy-wider"
                      type="checkbox"
                      checked={wider}
                      onChange={(e) => setWider(e.target.checked)}
                    />
                    {t("browser.privacyPanel.wider")}
                  </label>
                )}
              </section>
            )}
            {out && (
              <section
                data-testid="browser-privacy-results"
                data-failed={out.failed.length}
                data-cleared={out.cleared.length}
                role="status"
              >
                <p>
                  {t("browser.privacyPanel.result", { ok: out.cleared.length, failed: out.failed.length })}
                </p>
                {out.failed.map(({ pair, reason }) => (
                  <p key={pair.identityId + pair.category}>
                    {name(pair.identityId)} · {t(`browser.privacyPanel.kinds.${pair.category}`)}: {reason}
                  </p>
                ))}
              </section>
            )}
          </div>
        </Modal>
      )}
    </>
  );
}
