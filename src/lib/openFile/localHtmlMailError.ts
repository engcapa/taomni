/** Translate only known Core detail IDs. No native path or module response
 * belongs in a Mail notification or the Settings copy-details action. */
export function mailHtmlFailureLabel(cause: unknown) {
  switch ((cause as { detailId?: string } | null)?.detailId) {
    case "mail-approval-denied":
      return "html.mailNotOpened";
    case "mail-approval-pending":
      return "html.mailAwaiting";
    case "mail-permission-storage":
      return "html.mailStorage";
    case "mail-permission-changed":
      return "html.mailChanged";
    case "mail-registration":
    case "mail-registration-changed":
      return "html.mailUnavailable";
    case "mail-request-consumed":
    case "mail-review-expired":
      return "html.mailExpired";
    case "attachment-delivery-required":
    case "mail-request-changed":
      return "html.mailDelivery";
    case "preview-locked":
      return "html.mailLocked";
    default:
      return undefined;
  }
}
