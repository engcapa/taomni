import { useRef, type KeyboardEvent } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { Translate } from "./control";
import type { DialogReply, WebDialog } from "./webDialogs";

export function WebDialogPrompt({ dialog, reply, t, returnFocus }: {
  dialog: WebDialog;
  reply: DialogReply;
  t: Translate;
  returnFocus?: HTMLElement | null;
}) {
  // Passwords never enter shared React state, history or site settings.
  const input = useRef<HTMLInputElement>(null);
  const password = useRef<HTMLInputElement>(null);
  const { code, message, origin, initial } = dialog;
  const login = code === 6;
  const leave = code === 4 || code === 5;
  const title = login ? t("Sign in to website", "登录网站") :
    code === 5 ? t("Reload this page?", "重新加载此页？") :
    leave ? t("Leave this page?", "离开此页？") :
    code === 1 ? t("Website alert", "网站提示") :
    code === 2 ? t("Website confirmation", "网站确认") : t("Website prompt", "网站输入");
  const focus = login ? "username" : code === 3 ? "text" : leave ? "cancel" : "confirm";
  function finish(accept: boolean) {
    reply(dialog, {
      accept,
      ...(accept && login && { username: input.current?.value, password: password.current?.value }),
      ...(accept && code === 3 && { text: input.current?.value }),
    });
    if (password.current) password.current.value = "";
  }
  function enter(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat) return;
    event.preventDefault();
    event.stopPropagation();
    finish(true);
  }
  return <Modal title={title} role={login ? "dialog" : "alertdialog"} testId="bv2-web-dialog"
    initialFocus={`[data-testid="bv2-web-dialog-${focus}"]`} returnFocus={returnFocus}
    onCancel={() => finish(false)} dismissOnBackdrop={false}
    footer={<>
      {code !== 1 && <Button onClick={() => finish(false)} data-testid="bv2-web-dialog-cancel">
        {leave ? t("Stay", "留在此页") : t("Cancel", "取消")}
      </Button>}
      <Button variant={leave ? "danger" : "primary"} onClick={() => finish(true)} data-testid="bv2-web-dialog-confirm">
        {login ? t("Sign in", "登录") : code === 5 ? t("Reload", "重新加载") :
          leave ? t("Leave", "离开") : t("OK", "确定")}
      </Button>
    </>}>
    <div className="tb-control" data-dialog-code={code}>
      <bdi dir="ltr" data-testid="bv2-web-dialog-origin" style={{ overflowWrap: "anywhere" }}>{origin}</bdi>
      {leave && <p>{t("Changes you made may not be saved.", "所做的更改可能不会保存。")}</p>}
      {login && origin.startsWith("http:") && <p role="alert" data-testid="bv2-web-dialog-insecure">
        {t("This site uses HTTP. Your credentials may be visible on the network.",
          "此网站使用 HTTP，网络中的其他人可能会看到你的凭据。")}
      </p>}
      {message && <p dir="auto" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}
        data-testid="bv2-web-dialog-message">{message}</p>}
      {code === 3 && <label>{t("Response", "回复")}
        <input ref={input} data-testid="bv2-web-dialog-text" maxLength={2048} autoComplete="off"
          defaultValue={initial} onKeyDown={enter} onFocus={(e) => e.currentTarget.select()} />
      </label>}
      {login && <>
        <label>{t("Username", "用户名")}
          <input ref={input} autoComplete="off" autoCapitalize="none" maxLength={2048} spellCheck={false}
            onKeyDown={enter} data-testid="bv2-web-dialog-username" />
        </label>
        <label>{t("Password", "密码")}
          <input ref={password} type="password" autoComplete="off" maxLength={2048}
            onKeyDown={enter} data-testid="bv2-web-dialog-password" />
        </label>
      </>}
    </div>
  </Modal>;
}
