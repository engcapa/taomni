import { useEffect, useRef } from "react";
import { requestLeaveConfirmation } from "../../lib/browser/closeCoordinator";
import { cancelOwnedLeaveConfirmation, type BrowserLeavePromptRequest } from "../../lib/browser/closePromptStore";

/** A retired settings editor may cancel its own prompt, never another window
 * operation's modal. The IPC layer still revalidates approved route changes. */
export function useAppProxyLeaveReview() {
  const own = useRef<BrowserLeavePromptRequest | null>(null);
  useEffect(() => () => {
    if (own.current) cancelOwnedLeaveConfirmation(own.current);
    own.current = null;
  }, []);
  return async (request: BrowserLeavePromptRequest) => {
    own.current = request;
    try { return await requestLeaveConfirmation(request); }
    finally { if (own.current === request) own.current = null; }
  };
}
