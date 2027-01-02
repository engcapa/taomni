#!/usr/bin/env bash
set -euo pipefail
# Keep credentials out of the builder. The signer restores and validates
# only the four known framework aliases for the duration of codesign.
python -I -B "$(dirname "$0")/portable.py" sign "${MODULE_PLATFORM:?}" "$1" "$2" "$3"
