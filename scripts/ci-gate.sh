#!/usr/bin/env bash
set -euo pipefail
test "$ROUTING" = success
case "$REQUIRED:$RESULT" in
  true:success|false:skipped) exit 0 ;;
  *) exit 1 ;;
esac
