# Linux Core file entry and exit

This local supplement exercises the system file arguments in a fresh X11
session, including a second process handing a file URI to the first.
It covers the default **source editor**. The preview policies and the
desktop file manager's packaged association have separate acceptance cases.

Use an unprivileged Debian x86-64 account with the prerequisites in the
[bookmark observation](../../bookmarks/README.md), including the project's
QA Python environment, system GI, AT-SPI, private X11 and bubblewrap.
The two observers share [the desktop launcher and controls](../../x11/).
Use only a trusted local build, an empty temporary desktop and synthetic
files. From the matching checkout root, with no other Native run active,
supply the absolute release binary and independently recorded SHA-256
values from the build.

```sh
suite=qa-ui-auto-tests/native/browser-v2/lifecycle/linux-core
python -B -m unittest discover -s "$suite"
python -B -m unittest discover -s "$suite/../../x11"
PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -B "$suite/run.py" \
  "$RELEASE_BINARY" --source-sha256 "$SOURCE_SHA256" --binary-sha256 "$BINARY_SHA256"
```

The default requires the original release-profile QA path and matching
build metadata. Add `--production` only for a separately built local
`tauri build --no-bundle` release. That check requires the expected production
profile to appear at runtime and an operator-provided binary digest.
It cannot establish signing provenance. The optional `--usr-overlay` and
`--fonts-overlay` must come from the trusted desktop setup.

1. Recheck the checkout, retired names, positive handlers, binary, ELF
   imports and resources. Mount only the needed payload and observation
   files. The private home starts empty and only loopback is available.
2. Start with an absolute HTML path, then submit an HTM file URI through
   a second process. Both names include spaces, a literal `%20` and `#`.
   Verify one process and one window, a loaded WebKitGTK library and
   owned WebKit content and network children. Check for retired images.
3. Cancel window close, reopen the first tab and return to the second.
   At all five checkpoints compare selected tab, accessible source,
   disabled Save and byte-exact clipboard output after a single physical
   Ctrl+A and Ctrl+C. Preserve both original files.
4. Confirm exit. Check that the application and WebKit children leave.
   The synthetic asset listener must see only the two positive control
   connections bracketing the whole session.

Review the printed `qa-ui-auto-report/_local/linux-os-open-*` directory.
The outer check rereads the snapshots, settled frames and checkpoints
and verifies unchanged inputs before writing `observation.json`.
Pre-input accessibility observations may precede first paint. Keep
failed observations for diagnosis. These local records cannot substitute
for hosted verification, other desktops or a packaged upgrade.

## Compare Linux Core case receipts with a selected plan

[review_runs.py](review_runs.py) reconciles the two execution modes of a local Linux QA selection. Use a clean, pinned checkout and an explicit Linux selection from `qa_ui_auto.ci plan --scope selected --platforms linux --native-release` containing both modes. Keep the plan and its SHA-256 from planning. Provide the original run directories, including failed attempts, beneath each checkout's `qa-ui-auto-report`. If Native was built and executed in another clean checkout at the same revision, pass that root separately. Supply the independently recorded binary digest from that build for all Native attempts.

```sh
suite=qa-ui-auto-tests/native/browser-v2/lifecycle/linux-core
python -B "$suite/review_runs.py" --checkout "$browser_root" --head "$commit" \
  --plan "$plan" --plan-sha256 "$plan_digest" \
  --native-checkout "$native_root" --binary-sha256 "$binary_digest" \
  "$browser_run" "$native_run"
```

The report covers only the supplied runs. Exit 0 requires every planned case in each mode to have passed on all supplied attempts. Exit 1 returns the same report with omissions, failures, skips or conflicting outcomes. Exit 2 rejects inconsistent evidence. Reconcile older inputs against their own checkout and plan. The checkout identifies the comparison inputs. A matching source, runner and case digest does not prove which Git revision was checked out at execution. This is a local diagnosis. Hosted checks, visual review, signed package acceptance and G-CEF-01 remain separate.
