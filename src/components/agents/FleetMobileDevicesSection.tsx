import { useCallback, useEffect, useState } from "react";
import { ShieldCheck, Smartphone } from "lucide-react";
import { useT } from "../../lib/i18n";
import {
  mobileBeginPersonVerify,
  mobileListStatus,
  mobileSetDeviceCapabilities,
  mobileVerifyPerson,
  type MobileDeviceCapabilities,
  type MobilePairedDevice,
} from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";

const DEFAULT_CAPS: MobileDeviceCapabilities = {
  observe: true,
  reply: false,
  approve: false,
  operate: false,
};

/** Desktop management UI for paired mobile capabilities & single-use person verification (R3-05, R3-13). */
export function FleetMobileDevicesSection() {
  const t = useT();
  const [devices, setDevices] = useState<MobilePairedDevice[]>([]);
  const [busyDevice, setBusyDevice] = useState<string | null>(null);
  const [challenges, setChallenges] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const status = await mobileListStatus();
      setDevices(Array.isArray(status.devices) ? status.devices : []);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const toggleCapability = async (
    dev: MobilePairedDevice,
    key: keyof MobileDeviceCapabilities,
  ) => {
    setBusyDevice(dev.id);
    try {
      const cur = dev.capabilities ?? DEFAULT_CAPS;
      const next: MobileDeviceCapabilities = { ...cur, [key]: !cur[key] };
      await mobileSetDeviceCapabilities(dev.id, next);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyDevice(null);
    }
  };

  const beginVerify = async (deviceId: string) => {
    setBusyDevice(deviceId);
    try {
      const res = await mobileBeginPersonVerify(deviceId);
      setChallenges((prev) => ({ ...prev, [deviceId]: res.challenge_code }));
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyDevice(null);
    }
  };

  const confirmVerify = async (deviceId: string) => {
    const code = challenges[deviceId];
    if (!code) return;
    setBusyDevice(deviceId);
    try {
      await mobileVerifyPerson(deviceId, code);
      setChallenges((prev) => {
        const next = { ...prev };
        delete next[deviceId];
        return next;
      });
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyDevice(null);
    }
  };

  const capLabels: { key: keyof MobileDeviceCapabilities; label: string }[] = [
    { key: "observe", label: t("orchestration.mobileCapObserve") },
    { key: "reply", label: t("orchestration.mobileCapReply") },
    { key: "approve", label: t("orchestration.mobileCapApprove") },
    { key: "operate", label: t("orchestration.mobileCapOperate") },
  ];

  return (
    <section
      data-testid="fleet-mobile-devices"
      className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2"
    >
      <div className="inline-flex items-center gap-1.5 font-medium text-[var(--taomni-text)]">
        <Smartphone className="size-3.5" />
        {t("orchestration.mobileSectionTitle")}
      </div>
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.mobileSectionHint")}</p>
      {error && (
        <p role="alert" data-testid="fleet-mobile-error" className="text-[var(--taomni-danger-text)]">
          {error}
        </p>
      )}
      {devices.length === 0 ? (
        <p data-testid="fleet-mobile-empty" className="text-[var(--taomni-text-muted)]">
          {t("orchestration.mobileNoDevices")}
        </p>
      ) : (
        <ul className="space-y-2">
          {devices.map((dev) => {
            const caps = dev.capabilities ?? DEFAULT_CAPS;
            const challenge = challenges[dev.id];
            const busy = busyDevice === dev.id;
            return (
              <li
                key={dev.id}
                data-testid={`fleet-mobile-device-${dev.id}`}
                className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] p-2.5 space-y-2"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium text-[var(--taomni-text)]">
                    {dev.label} <span className="font-mono text-[var(--taomni-text-muted)]">({dev.id})</span>
                  </span>
                  {dev.person_verified_at ? (
                    <span
                      data-testid={`fleet-mobile-verified-${dev.id}`}
                      className="inline-flex items-center gap-1 text-[var(--taomni-success-text)]"
                    >
                      <ShieldCheck className="size-3.5" />
                      {t("orchestration.mobileVerified")}
                    </span>
                  ) : null}
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  {capLabels.map(({ key, label }) => (
                    <Button
                      key={key}
                      data-testid={`fleet-mobile-cap-${dev.id}-${key}`}
                      aria-pressed={caps[key]}
                      disabled={busy}
                      variant={caps[key] ? "primary" : "default"}
                      onClick={() => void toggleCapability(dev, key)}
                      className="px-2 py-0.5 text-ui-small"
                    >
                      {label}
                    </Button>
                  ))}
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {!challenge ? (
                    <Button
                      data-testid={`fleet-mobile-begin-verify-${dev.id}`}
                      disabled={busy}
                      onClick={() => void beginVerify(dev.id)}
                      className="px-2 py-1 text-ui-small"
                    >
                      {t("orchestration.mobileVerifyBegin")}
                    </Button>
                  ) : (
                    <>
                      <span
                        data-testid={`fleet-mobile-challenge-${dev.id}`}
                        className="font-mono text-[var(--taomni-warning-text)]"
                      >
                        {t("orchestration.mobileVerifyChallenge", { code: challenge })}
                      </span>
                      <Button
                        variant="primary"
                        data-testid={`fleet-mobile-confirm-verify-${dev.id}`}
                        disabled={busy}
                        onClick={() => void confirmVerify(dev.id)}
                        className="px-2 py-1 text-ui-small"
                      >
                        {t("orchestration.mobileVerifyConfirm")}
                      </Button>
                    </>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
