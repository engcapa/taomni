# Attended Windows Mail HTML round trip

This is the manual branch of [TC-BV2-OFFLINE-MAIL-001](../../../cases/TC-BV2-OFFLINE-MAIL-001-read-only-attachment-source.testcase.yaml). The normal case selects Notepad and never requests preview approval. This branch covers [V-01C-ONCE and V-01C-REVOKE](../../../../docs-feature/tao-browser-v2/mail-html-permission.md).

**Run only with an operator present.** Before each new request, tell the operator that the native Mail permission window will appear, explain the intended choice, and wait for confirmation. The operator opens the attachment and acts on the native dialog. Stop on an unexpected dialog. Do not use scripted dialog choices, preapproved settings samples or Browser mode.

## Prepare the attended branch

1. Use a disposable Windows Native `com.taomni.app.qa` profile and the matching release binary. Record the source revision, build and case digests, platform, and signed Mail version and SHA-256. Install and enable the real Mail package through the ordinary verified installation route. Retain the matching signed package provenance and the active host and renderer identity. The Hello module in TC-MODULES-016 cannot provide this evidence.
2. In an attended harness, keep the original 001 case identity and its `reset_db`, `file_open_files` and `file_open_mail` fixtures alive. Use the English UI. Follow the case through the HTML association selector at step 9. Choose the built-in `taomni` handler and verify both HTML extensions. Refresh `mail-html-permission` and require `mail-html-state[data-state="none"]` with withdrawal disabled.
3. Follow steps 13–22 to connect the loopback IMAP account and select **Account-level AI policy**. Require both `policy.txt` and `report.htm`. Stop before the normal case's double-click. Do not reuse a completed session or acquire a replacement fixture between windows.
4. After the operator confirms readiness, have them double-click **report.htm** and choose **Allow once**. Require one prompt owned by the main window and a single loaded Mail preview. Record the human decision separately from the subsequent driver observations. Abort on unexpected automatic approval or an additional prompt.

## Observe the round trip

The [continuation](return_attachment.py) accepts the existing native step context after the above manual checkpoint. It has no application launcher or dialog-answering step. With the QA scripts and this directory on the Python import path, call it from the attended harness with its live `NativeStepContext` named `nctx`.

```python
from return_attachment import continue_after_approval

continue_after_approval(nctx, open_child=True)
```

Repeat in a fresh attended profile with `open_child=False`. Each attempt needs its own operator confirmation and approval. The continuation uses standard native verbs and a read-only file observer. It fails if it cannot verify the controlled fixture. When running the same checks manually, record the following checkpoints in order.

| Checkpoint | Required observation |
| --- | --- |
| Original main window | One ready local tab, source `mail-attachment`, read-only Mail banner, single-file scope and disabled page scripts. Record the document identity and generation. The only file in the temporary directory must be the original 105-byte MIME report with SHA-256 `ba87798211323ad36cf1e94c6993a2980857edda54efe9554c7db47a84af296c`. |
| Detach group | A separate native window receives the same tab as a pending reference. No preview, source or frame appears. The original file remains live. |
| Optional child read | For the first attempt, use the pending card's Open button. The ready tab keeps the same document and file. For the second attempt leave the card untouched. |
| Return to main | Use **Return to main**. The child must close. The original main window contains only the returned pending card, with no automatic content. |
| Explicit main read | Open that card. Require the same read-only Mail report, split source containing **Read-only IMAP report**, non-editable content and disabled Save. Refresh. Every transition advances the generation while preserving the document ID, path, file identity and bytes. No new approval is permitted for this document. |
| Final close | Close the returned tab. Check that both file and directory disappear, refresh permission and require `none` with withdrawal disabled. Check both windows for runtime errors. |

## Revoke before reopening

In another attended attempt, stop after **Return to main**. Open File opening settings while the returned card is still pending. Verify access applies only to this attachment. Cancel withdrawal with Esc and confirm that the card and file remain. Confirm withdrawal in Settings, then require removal of the pending card and its temporary directory with no content displayed. Refresh permission and require `none`. Starting a separate delivery again requires fresh operator confirmation.

Record a failed, incomplete or unrun checkpoint as such. Save sanitized results without paths, attachment text, credentials or preview tokens. The automated source-only case, local unit tests and this continuation alone cannot attest a real human approval or close the remaining session, persistence and profile-isolation checks.
