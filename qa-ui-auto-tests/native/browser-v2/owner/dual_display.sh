#!/bin/bash
# Already-built, isolated native QA release only. Both X servers are disposable.
set -euo pipefail
umask 077
ulimit -c 0
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false PYTHONDONTWRITEBYTECODE=1
runner="$(cd "$(dirname "$0")" && pwd -P)/run_owner.py"
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp -noreset' bash -c '
export QA_DESKTOP_SCREEN="$DISPLAY" QA_DESKTOP_AUTH="$XAUTHORITY"
exec xvfb-run -a -s "-screen 0 1440x900x24 -nolisten tcp -noreset" python3 -B "$@"
' owner "$runner" "$@"
