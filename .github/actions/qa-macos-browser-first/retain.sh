#!/usr/bin/env bash
set -euo pipefail

# The upload is complete. Check the evidence before vacating the checkout
# path, and never move the parent selection or the next shard's fixtures.
if [[ ! "$QA_PREVIEW_ID" =~ ^macos-browser-shard-[1-4]$ ]]; then
  echo 'Invalid browser shard ID' >&2
  exit 1
fi
checkout=qa-ui-auto-report/second-checkout
reports="$checkout/qa-ui-auto-report"
if [[ ! -d "$checkout" || -L "$checkout" || -L "$reports" ]]; then
  echo 'Missing or redirected browser checkout' >&2
  exit 1
fi
cmp qa-ui-auto-report/selection.json "$reports/selection.json"
receipts=("$reports/$QA_PREVIEW_ID"/run-*/runner_receipt.json)
if [[ ${#receipts[@]} != 1 || ! -f "${receipts[0]}" || -L "${receipts[0]}" ]]; then
  echo "Expected one original receipt for $QA_PREVIEW_ID" >&2
  exit 1
fi

prior="$(mktemp -d "$RUNNER_TEMP/qa-preview.XXXXXXXX")"
mv "$checkout" "$prior/"
if [[ -d "$RUNNER_TEMP/taomni-qa-artifacts" ]]; then
  mv "$RUNNER_TEMP/taomni-qa-artifacts" "$prior/"
fi
