import { useEffect, useState } from "react";
import { useT } from "../../../lib/i18n";
import { writeText } from "../../../lib/clipboard";
import { qrSvgModel, type QrSvgModel } from "../../../lib/mfa/qrSvg";
import { Button } from "../../ui/Button";

// Mirror device_flow::validate_verification_url. Never pass a challenge to a
// remote QR service, a shortening service or a persisted renderer store.
function trusted(value: string) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" && !url.port && !url.username && !url.password && !url.hash &&
      ((url.hostname === "accounts.feishu.cn" && url.pathname === "/oauth/v1/device/verify") ||
        (url.hostname === "open.feishu.cn" && url.pathname === "/page/cli"));
  } catch { return false; }
}

export function FeishuChallenge({ url, open }: { url: string; open: () => void }) {
  const t = useT();
  const [qr, setQr] = useState<QrSvgModel | null>();
  const [copy, setCopy] = useState<"copyDone" | "copyFailed">();
  const allowed = trusted(url);
  useEffect(() => {
    if (!allowed) return;
    let live = true;
    void qrSvgModel(url).then((model) => { if (live) setQr(model); }, () => { if (live) setQr(null); });
    return () => { live = false; };
  }, [url, allowed]);
  if (!allowed) return <span role="alert">{t("centralStorage.badLink")}</span>;
  return <div className="flex w-full flex-wrap items-center gap-3">
    {qr && <svg data-testid="feishu-auth-qr" role="img" aria-label={t("centralStorage.authQr")}
      viewBox={`0 0 ${qr.size} ${qr.size}`} width="208" height="208" shapeRendering="crispEdges">
      <rect width={qr.size} height={qr.size} fill="white" />
      <path fill="black" d={qr.path} />
    </svg>}
    <div className="min-w-0 flex-1 space-y-2">
      <p>{t(qr === null ? "centralStorage.qrFallback" : "centralStorage.scan")}</p>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="feishu-auth-open" onClick={open}>{t("remoteBackup.openAuthorization")}</Button>
        <Button data-testid="feishu-auth-copy" onClick={() => {
          void writeText(url).then(() => setCopy("copyDone"), () => setCopy("copyFailed"));
        }}>{t("centralStorage.copyLink")}</Button>
      </div>
      {copy && <p role="status" data-testid={copy === "copyDone" ? "feishu-auth-copied" : undefined}>{t("centralStorage." + copy)}</p>}
    </div>
  </div>;
}
