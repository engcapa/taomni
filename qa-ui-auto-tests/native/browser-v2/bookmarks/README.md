# Linux bookmark import on WebKitGTK

This is a local V-03 supplement to TC-BV2-SESSION-002. WebKitGTK 2.52.6
routes a file input to the automation session under WebDriver. It cancels
the chooser if no automation-supplied files are pending. See
[WebPageProxy](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/WebPageProxy.cpp#L9826-L9832)
and [WebAutomationSession](https://github.com/WebKit/WebKit/blob/webkitgtk-2.52.6/Source/WebKit/UIProcess/Automation/WebAutomationSession.cpp#L1300).
Retain the 61-step Browser case and the real Linux Save case separately.

Run **only on a trusted local QA checkout**. Use an unprivileged Linux
account with a merged /usr, bubblewrap and nested user namespaces,
the project's QA Python environment, a matching release-profile QA build,
and a desktop with Xvfb, xauth, Xfwm4, DBus, AT-SPI, WebKitGTK 4.1,
xdotool, xclip, wmctrl, system Python 3.11+, GI (Atspi 2.0) and Pillow.
The default English layout, window size and text scale are deliberate.
Unexpected owners, transforms and chooser titles fail the observation.

First run just TC-BV2-SESSION-002 with the Native runner in the same
checkout. Keep its report under `qa-ui-auto-report/` untouched. From
the repository root, with no other Native run in progress, substitute
the real absolute folder for `$RUN`.

```sh
suite=qa-ui-auto-tests/native/browser-v2/bookmarks
python -B -m unittest discover -s "$suite"
PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -B "$suite/run.py" "$RUN"
```

A trusted local desktop sysroot can be supplied as `--usr-overlay /absolute/path/usr`
and a fontconfig directory containing `taomni-qa-fonts.conf` as
`--fonts-overlay /absolute/path/fonts`. Both are operator-provided test
infrastructure. Never take these paths from a report or an export.

The outer process verifies the Native receipt, run and case identities,
application and artifact hashes, three Save decisions, exact synthetic
schemas and complete destinations. Only the two validated exports, the
observer and the QA payload enter a fresh desktop with private clipboard,
network, home and DBus. No WebDriver, fake file chooser, DOM injection,
database writes by the observer or real system browser are involved.

1. Dismiss the system picker. Hold each subsequent picker open for at
   least eight seconds. Cancel the first application preview.
2. Import the very same JSON, then the CSV. Verify the preview, the
   duplicate name, the complete stored addresses and zero handoffs.
3. Double-click each row, copy the link and check the clipboard. Double-click
   again and choose the system action. Check one exact handoff and the
   matching recent session per confirmation through normal desktop exit.

Check the printed `qa-ui-auto-report/_local/linux-bookmarks-*` directory.
Review the screens, dialog and AT-SPI snapshots, SQLite observations and
private receiver log locally. A successful exit writes `driverless.json`
binding these outputs to the original run and test sources. This record is
supplementary, cannot stand in for a runner receipt and must never be
uploaded as hosted verification. A missing record is incomplete evidence.
