#!/usr/bin/env bash
# Convenience entry point: the unit tests live in tests/lib_test.sh.
set -euo pipefail
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec bash "$HERE/tests/lib_test.sh" "$@"
