import { useRef, useState } from "react";
import { useT } from "../../lib/i18n";

type Props = {
  testId?: string;
  embedded: boolean;
  username: string;
  configured: boolean;
  persist: (value: string) => Promise<boolean>;
};

/** The application editor receives only hasUsername from Core. Saving a
 * prefix would drop the old password binding and erase the next keystroke.
 * Keep only the current owner's new text until the edit is complete. */
export function AppProxyUsernameField({ testId, embedded, username, configured, persist }: Props) {
  const t = useT();
  const [draft, setDraft] = useState("");
  const pending = useRef<string | null>(null);
  const composing = useRef(false);
  const label = t("settings.appProxyUsername");
  const common = {
    type: "text", "data-testid": testId, "aria-label": label,
    className: "taomni-input h-7 w-full text-ui-body",
    placeholder: configured ? t("settings.appProxyUsernameReplacement") : label,
  };

  // Feature editors own their own Apply/Cancel draft, including the username.
  if (embedded) {
    return <input {...common} value={username}
      onChange={event => void persist(event.currentTarget.value)} />;
  }

  function finish(submit: boolean) {
    const value = pending.current;
    pending.current = null;
    composing.current = false;
    setDraft("");
    // Empty means an explicit deletion. Null means the field was untouched.
    if (submit && value !== null) void persist(value);
  }

  return <input {...common} value={draft} autoComplete="off"
    onCompositionStart={() => { composing.current = true; }}
    onCompositionEnd={() => { composing.current = false; }}
    onChange={event => {
      const input = event.currentTarget;
      if (input.ownerDocument.activeElement !== input) return;
      pending.current = input.value;
      setDraft(input.value);
    }}
    onBlur={() => finish(!composing.current)}
    onKeyDown={event => {
      if (pending.current === null || composing.current || event.nativeEvent.isComposing ||
          event.nativeEvent.keyCode === 229 || event.repeat || event.altKey || event.metaKey || event.ctrlKey) return;
      if (event.key !== "Escape" && event.key !== "Enter") return;
      event.preventDefault();
      event.stopPropagation();
      finish(event.key === "Enter");
    }}
  />;
}
