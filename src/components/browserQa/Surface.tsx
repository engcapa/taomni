import { useEffect, useRef, type RefObject, type MouseEvent } from "react";
import { height, width, type SurfaceChannel } from "./channel";

const special = new Map([
  ["Backspace", 8], ["Enter", 13], ["End", 35], ["Home", 36], ["ArrowLeft", 37],
  ["ArrowUp", 38], ["ArrowRight", 39], ["ArrowDown", 40], ["Delete", 46],
]);

export function position(event: Pick<MouseEvent, "clientX" | "clientY" | "currentTarget">) {
  const box = event.currentTarget.getBoundingClientRect();
  if (!box.width || !box.height) return null;
  const x = Math.floor((event.clientX - box.left) * width / box.width);
  const y = Math.floor((event.clientY - box.top) * height / box.height);
  return x >= 0 && x < width && y >= 0 && y < height ? { x, y } : null;
}

export function Surface({ id, label, channel, canvas }: {
  id: number;
  label: string;
  channel: SurfaceChannel;
  canvas: RefObject<HTMLCanvasElement | null>;
}) {
  const input = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const owner = useRef(0);

  useEffect(() => {
    const node = input.current;
    if (!node) return;
    const scroll = (event: WheelEvent) => {
      const box = node.getBoundingClientRect();
      if (!box.width || !box.height || !event.deltaY || event.ctrlKey || event.metaKey) return;
      event.preventDefault();
      channel.input(id, "L", event.deltaY < 0 ? 1 : 2,
        Math.min(width - 1, Math.max(0, Math.floor((event.clientX - box.left) * width / box.width))),
        Math.min(height - 1, Math.max(0, Math.floor((event.clientY - box.top) * height / box.height))));
    };
    node.addEventListener("wheel", scroll, { passive: false });
    return () => node.removeEventListener("wheel", scroll);
  }, [channel, id]);

  function commit(value: string) {
    for (const char of Array.from(value).slice(0, 64)) {
      const code = char.codePointAt(0)!;
      if (code >= 32 && code <= 65535 && code !== 127 && !(code >= 0xd800 && code <= 0xdfff)) {
        channel.input(id, "T", code);
      }
    }
  }

  return <div className="relative w-full max-w-[800px] aspect-[8/5] mx-auto">
    <canvas ref={canvas} width={width} height={height} className="block w-full h-full" aria-hidden="true" />
    <textarea ref={input} aria-label={label} data-testid="cef-qa-surface"
      className="absolute inset-0 w-full h-full resize-none bg-transparent text-transparent caret-transparent focus-visible:outline-2 focus-visible:outline-[var(--taomni-focus-ring)]"
      spellCheck={false} autoComplete="off" autoCapitalize="off"
      onContextMenu={event => event.preventDefault()}
      onDrop={event => event.preventDefault()} onPaste={event => event.preventDefault()}
      onClick={event => {
        const point = position(event);
        if (point && event.detail) channel.input(id, "C", 0, point.x, point.y);
      }}
      onFocus={() => channel.input(id, "D")}
      onBlur={event => {
        composing.current = false;
        owner.current = 0;
        event.currentTarget.value = "";
        channel.input(id, "U");
      }}
      onCompositionStart={() => {
        owner.current = id;
        composing.current = true;
      }}
      onCompositionEnd={event => {
        if (composing.current && owner.current === id) commit(event.data);
        composing.current = false;
        event.currentTarget.value = "";
      }}
      onInput={event => {
        if (composing.current) return;
        const native = event.nativeEvent as InputEvent;
        if (native.inputType === "insertText" && native.data) commit(native.data);
        event.currentTarget.value = "";
      }}
      onKeyDown={event => {
        if (composing.current || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        if (event.metaKey || event.ctrlKey || event.altKey) return;
        const code = special.get(event.key);
        if (!code) return;
        event.preventDefault();
        event.stopPropagation();
        channel.input(id, "K", code);
      }} />
  </div>;
}
