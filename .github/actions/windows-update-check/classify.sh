#!/usr/bin/env bash
set -euo pipefail
# Only the Windows 11 ARM hosted desktop has been observed to start Explorer
# without registering SWC_DESKTOP. The test itself remains a failed test.
[[ "$RUNNER_OS" == Windows && "$RUNNER_ARCH" == ARM64 ]]
log="${1:?Missing test log}"
grep -Fq 'TAOMNI_QA_DESKTOP_DISPATCH_UNAVAILABLE' "$log"
grep -Fq 'TAOMNI_QA_INSTALLER_FALLBACK_VERIFIED' "$log"
grep -Fq 'test windows_update_relaunch::tests::desktop_environment_after_update ... FAILED' "$log"
grep -Fq 'test result: FAILED. 0 passed; 1 failed;' "$log"
message='Windows ARM64 desktop relaunch test failed. Explorer supplied no desktop dispatch. Installer fallback and argument forwarding were verified. Desktop environment handoff remains unverified.'
echo "::warning::$message"
echo "$message" >> "$GITHUB_STEP_SUMMARY"
