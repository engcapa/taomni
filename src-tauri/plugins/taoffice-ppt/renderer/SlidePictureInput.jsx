import { Image, Loader2 } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";

const { React } = globalThis.__taomniHost;

export function SlidePictureInput({ slide, revision, active, disabled, busy, descriptionId, change, choosePicture, label }) {
  const input = React.useRef(null);
  const button = React.useRef(null);
  const requested = React.useRef(null);
  const latest = React.useRef(null);
  const [selecting, setSelecting] = React.useState(false);
  const [error, setError] = React.useState("");
  latest.current = { slide, revision, active, disabled, busy, change };

  function open() {
    if (!active || disabled || busy || (choosePicture && requested.current)) return;
    const request = { slide, revision };
    requested.current = request;
    setError("");
    if (!choosePicture) {
      input.current.click();
      return;
    }
    setSelecting(true);
    void choosePicture().then(
      (file) => finish(file, request),
      (reason) => {
        if (matches(request)) {
          setError(reason?.message ?? String(reason));
          restoreFocus();
        }
        if (requested.current === request) requested.current = null;
      },
    ).finally(() => setSelecting(false));
  }

  function select(event) {
    const file = event.currentTarget.files[0];
    event.currentTarget.value = "";
    finish(file, requested.current);
  }

  function matches(request) {
    const current = latest.current;
    return request && requested.current === request && current.active && !current.disabled && !current.busy
      && current.slide === request.slide && current.revision === request.revision && button.current?.isConnected;
  }

  function restoreFocus() {
    if (document.activeElement === document.body || document.activeElement === input.current) {
      button.current?.focus({ preventScroll: true });
    }
  }

  function finish(file, request) {
    const current = matches(request);
    if (requested.current === request) requested.current = null;
    if (!current) return;
    restoreFocus();
    if (file) void latest.current.change("picture", file);
  }

  return <>
    <IconButton ref={button} className="taoffice-ribbon-icon" data-testid="taoffice-ppt-insert-picture"
      label={label("插入图片…", "Insert picture…")} disabled={disabled} aria-disabled={busy || selecting || undefined}
      aria-busy={selecting || undefined}
      aria-describedby={descriptionId} onClick={open}>
      {selecting ? <Loader2 size={14} aria-hidden="true" className="animate-spin" /> : <Image size={14} aria-hidden="true" />}
    </IconButton>
    {!choosePicture && <input type="file" accept="image/png,image/jpeg" hidden ref={input}
      data-testid="taoffice-ppt-picture-file" onChange={select} onCancel={() => finish(null, requested.current)} />}
    {error && <span role="alert" className="taoffice-ppt-structure-status">
      {label("无法读取所选图片。", "Could not read the selected picture.")} {error}
    </span>}
  </>;
}
