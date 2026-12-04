import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";

const { React } = globalThis.__taomniHost;

export function WorksheetTabName({ name, label, rename, close }) {
  const [value, setValue] = React.useState(name);
  const [error, setError] = React.useState("");
  const [pending, setPending] = React.useState(false);
  const input = React.useRef(null);
  const finishing = React.useRef(false);
  const errorId = React.useId();

  React.useLayoutEffect(() => {
    input.current.focus();
    input.current.select();
  }, []);

  async function finish(commit, restoreFocus) {
    if (finishing.current) return;
    finishing.current = true;
    const field = input.current;
    if (commit && field.value.trim() !== name) {
      setPending(true);
      try {
        if (!await rename(field.value.trim())) throw new Error(label("无法重命名工作表。", "Could not rename worksheet."));
      } catch (failure) {
        if (field.isConnected) {
          setError(failure.message);
          setPending(false);
          finishing.current = false;
        }
        return;
      }
    }
    if (field.isConnected) close(restoreFocus && document.activeElement === field);
  }

  return <>
    <DocumentTextInput ref={input} className="taomni-input taoffice-excel-tab-name"
      data-testid="taoffice-excel-tab-name" aria-label={label("工作表名称", "Worksheet name")}
      aria-invalid={!!error || undefined} aria-describedby={error ? errorId : undefined}
      maxLength={31} autoComplete="off" size={Math.max(6, value.length + 1)} value={value} readOnly={pending}
      onEdit={(next) => { setValue(next); setError(""); }}
      onBlur={() => { void finish(true, false); }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === "Escape" || event.key === "Enter") {
          event.preventDefault();
          void finish(event.key === "Enter", true);
        }
      }} />
    {error && <span id={errorId} role="alert" className="taoffice-excel-tab-error">{error}</span>}
  </>;
}
