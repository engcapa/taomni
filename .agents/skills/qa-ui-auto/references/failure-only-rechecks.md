# Exact failure-only GitHub rechecks

For a regression loop, retain the last **completed** full selection and its immutable original receipts (run, attempt, commit, group, case ID, case digest, whether it really started, and status). Do not derive a retry from a job label or from the aggregate's list of non-passes: internally that list can include legitimate fixture skips. Cross-check each group against its source-matched runner summary. Do not treat a missing receipt as a pass.

Use one manual **selected** run per new repair batch. Keep normal release settings, original runner images/profiles, original fixtures and checks. Supply:

- `head`: the commit on the push's branch; `exact_cases=true`; no features, tags, nightly policy or module profile.
- `platforms`, `modes`, `linux_profiles`: the narrowest original groups required. `case_ids`: a CSV of the exact union of requested case IDs.
- `base`: for an exact selected run only, the literal prefix `qa-retry-pairs-v1:` immediately followed by a JSON object. This reuses an otherwise unused manual-selected field; the impacted-scope base remains a git ref. Set it as a quoted argument/environment value; it is data, not shell code.

The JSON has precisely two fields: `from` (integer `run`, positive integer `attempt`, 40-character lowercase `head`, and `summary_sha256` prefixed with `sha256:`), and `pairs` (group to non-empty, duplicate-free case ID array). A group is `windows/native`, `macos/browser`, etc.; Linux Native also needs the **exact original** profile, for instance `linux/native/ubuntu-22.04-x11`. The dispatcher verifies the source reference against authentic prior artifacts; the planner bounds the actual requested scope, not the truth of an arbitrary historical claim.

Before sending, run the normal planner with the same `--scope selected --event-name workflow_dispatch --exact-cases --base "$PAIR_SPEC" --case-ids "$IDS"` and the same platforms, modes, profiles, release flag and commit as the dispatch. Compare all group/case pairs, not just the union of IDs. An optional `paired_selection` in the plan, JSON result and Markdown summary explicitly describes this selected-only scope. The only possible additional cases are real declared **same-group prerequisites**; list them separately. A missing/unsupported requested pair is an error, never a silent platform expansion, skip or success. Other modes, PR checks, schedules and ordinary selections are unchanged.

After each actual targeted run, record current outcomes only for its executed pairs. Retain an unresolved failed pair when skipped, not run, or missing evidence, and record any new failure in a prerequisite. Track each genuine recovery with its own commit. An unselected historical green is **not run on this commit**, not a current pass or N/A. After all outstanding failed pairs have genuine passing targeted evidence, run the retained full acceptance selection **once**; any fresh regression restarts the failure-only loop.
