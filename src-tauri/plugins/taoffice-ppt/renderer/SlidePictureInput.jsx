import { Image } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";

const { React } = globalThis.__taomniHost;

export function SlidePictureInput({ slide, revision, active, disabled, busy, descriptionId, change, label }) {
  const input = React.useRef(null);
  const button = React.useRef(null);
  const requested = React.useRef(null);

  function open() {
    if (!active || disabled || busy) return;
    requested.current = { slide, revision };
    input.current.click();
  }

  function select(event) {
    const file = event.currentTarget.files[0];
    event.currentTarget.value = "";
    const request = requested.current;
    requested.current = null;
    if (!file || !active || disabled || busy || request?.slide !== slide || request.revision !== revision) return;
    if (document.activeElement === document.body || document.activeElement === input.current) {
      button.current?.focus({ preventScroll: true });
    }
    void change("picture", file);
  }

  return <>
    <IconButton ref={button} className="taoffice-ribbon-icon" data-testid="taoffice-ppt-insert-picture"
      label={label("插入图片…", "Insert picture…")} disabled={disabled} aria-disabled={busy || undefined}
      aria-describedby={descriptionId} onClick={open}>
      <Image size={17} aria-hidden="true" />
    </IconButton>
    <input type="file" accept="image/png,image/jpeg" hidden ref={input}
      data-testid="taoffice-ppt-picture-file" onChange={select} onCancel={() => {
        requested.current = null;
        if (active && document.activeElement === document.body) button.current?.focus({ preventScroll: true });
      }} />
  </>;
}
