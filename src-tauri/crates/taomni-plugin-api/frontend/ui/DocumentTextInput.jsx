const { React } = globalThis.__taomniHost;

export function DocumentTextInput({ as: Input = "input", value, onEdit, ...props }) {
  const composing = React.useRef(false);
  const [preedit, setPreedit] = React.useState(null);

  return <Input {...props} value={preedit ?? value}
    onCompositionStart={(event) => {
      composing.current = true;
      setPreedit(event.currentTarget.value);
    }}
    onCompositionEnd={(event) => {
      composing.current = false;
      setPreedit(null);
      onEdit(event.currentTarget.value);
    }}
    onChange={(event) => {
      const next = event.currentTarget.value;
      if (composing.current || event.nativeEvent.isComposing) {
        setPreedit(next);
      } else {
        setPreedit(null);
        onEdit(next);
      }
    }} />;
}
