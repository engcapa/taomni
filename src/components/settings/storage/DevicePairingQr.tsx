import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { decodeImageBlob, decodeVideoFrame } from "../../../lib/mfa/qrImage";
import { qrSvgModel, type QrSvgModel } from "../../../lib/mfa/qrSvg";
import type { Pending } from "../../../lib/storageSecurity";
import { Button } from "../../ui/Button";

type Challenge = Pick<Pending, "request" | "check">;

function payload(challenge: Challenge) {
  return `TAOMNI2/${challenge.request}/${challenge.check}`;
}

export function DevicePairingQr({ challenge }: { challenge: Challenge }) {
  const t = useT();
  const [model, setModel] = useState<QrSvgModel | null>();
  const text = payload(challenge);
  useEffect(() => {
    let live = true;
    setModel(undefined);
    void qrSvgModel(text).then(
      (result) => { if (live) setModel(result); },
      () => { if (live) setModel(null); },
    );
    return () => { live = false; };
  }, [text]);
  if (model === null) return <p role="status">{t("centralStorage.pairNoQr")}</p>;
  if (!model) return null;
  return <svg data-testid="storage-pair-qr" role="img" aria-label={t("centralStorage.pairQr")}
    className="max-w-full" width="212" height="212"
    viewBox={`0 0 ${model.size} ${model.size}`} shapeRendering="crispEdges">
    <rect width={model.size} height={model.size} fill="white" />
    <path fill="black" d={model.path} />
  </svg>;
}

interface ScannerProps {
  challenge: Challenge;
  disabled: boolean;
  onCompare: (matched: boolean) => void;
  onScanning: (scanning: boolean) => void;
}

// Only the exact challenge for the currently selected cloud request can match.
// Neither uploaded image bytes nor decoded text leave this component.
export function DevicePairingScanner({ challenge, disabled, onCompare, onScanning }: ScannerProps) {
  const t = useT();
  const video = useRef<HTMLVideoElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [camera, setCamera] = useState(false);
  const [decoding, setDecoding] = useState(false);
  const [problem, setProblem] = useState("");
  const epoch = useRef(0);
  const expected = payload(challenge);

  useLayoutEffect(() => {
    onScanning(camera || decoding);
    return () => onScanning(false);
  }, [camera, decoding, onScanning]);

  useEffect(() => {
    function stop() {
      epoch.current++;
      setCamera(false);
      setDecoding(false);
    }
    function hidden() { if (document.hidden) stop(); }
    window.addEventListener("blur", stop);
    document.addEventListener("visibilitychange", hidden);
    if (disabled) stop();
    return () => {
      epoch.current++;
      window.removeEventListener("blur", stop);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, [disabled, expected]);

  function compare(values: string[]) {
    // An ambiguous image (e.g. multiple visible invitations) is never accepted.
    const exact = values.length === 1 && values[0] === expected;
    setProblem(exact ? "" : "PAIR_MISMATCH");
    onCompare(exact);
  }

  useEffect(() => {
    if (!camera || disabled) return;
    const target = video.current;
    if (!target) return;
    const canvas = document.createElement("canvas");
    const session = ++epoch.current;
    let timer: number | undefined;
    let stream: MediaStream | undefined;
    function fail() {
      if (session !== epoch.current) return;
      setProblem("pairCameraFailed");
      setCamera(false);
    }
    async function scan() {
      if (!target || session !== epoch.current) return;
      const value = await decodeVideoFrame(target, canvas);
      if (session !== epoch.current) return;
      if (value !== null) {
        setCamera(false);
        compare([value]);
      } else {
        timer = window.setTimeout(() => void scan().catch(fail), 220);
      }
    }
    async function start() {
      if (!target) return;
      const media = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: { ideal: "environment" } }, audio: false,
      });
      if (session !== epoch.current) {
        media.getTracks().forEach((track) => track.stop());
        return;
      }
      stream = media;
      target.srcObject = media;
      await target.play();
      await scan();
    }
    void start().catch(fail);
    return () => {
      epoch.current++;
      window.clearTimeout(timer);
      stream?.getTracks().forEach((track) => track.stop());
      target.srcObject = null;
    };
  }, [camera, disabled, expected]);

  async function scanImage(file: File) {
    const session = ++epoch.current;
    setDecoding(true);
    setProblem("");
    onCompare(false);
    try {
      if (file.size > 16 * 1024 * 1024 || !/^image\/(?:png|jpeg|webp|bmp)$/i.test(file.type)) {
        throw new Error("unsupported");
      }
      const values = await decodeImageBlob(file);
      if (session === epoch.current) compare(values);
    } catch {
      if (session === epoch.current) setProblem("pairImageFailed");
    } finally {
      if (session === epoch.current) setDecoding(false);
    }
  }

  return <div className="space-y-2">
    <div className="flex flex-wrap gap-2">
      <Button data-testid="storage-pair-camera" disabled={disabled || decoding}
        aria-pressed={camera} onClick={() => {
          setProblem("");
          onCompare(false);
          setCamera(!camera);
        }}>{t(camera ? "centralStorage.pairStop" : "centralStorage.pairCamera")}</Button>
      <Button data-testid="storage-pair-image" busy={decoding} disabled={disabled || camera}
        onClick={() => picker.current?.click()}>{t("centralStorage.pairImage")}</Button>
      <input ref={picker} data-testid="storage-pair-file" hidden type="file"
        aria-label={t("centralStorage.pairImage")} disabled={disabled || camera || decoding}
        accept="image/png,image/jpeg,image/webp,image/bmp" onChange={(event) => {
          const file = event.currentTarget.files?.[0];
          event.currentTarget.value = "";
          if (file) void scanImage(file);
        }} />
    </div>
    {camera && <video ref={video} className="max-h-48 max-w-full rounded-md" muted playsInline
      aria-label={t("centralStorage.pairCamera")} />}
    {problem && <p data-testid="storage-pair-scan-error" role="alert">{t("centralStorage." + problem)}</p>}
  </div>;
}
