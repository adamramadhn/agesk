#!/usr/bin/env bash
# Fails when a non-UI crate depends (normal dependencies, transitively) on nsh or tokio.
# Rule (docs/DECISIONS.md, "Lapisan crate"): agesk-protocol, agesk-core and agesk-service
# stay platform-free.
set -euo pipefail
cd "$(dirname "$0")/.."

crates=(agesk-protocol agesk-core agesk-service)
forbidden='^(nsh-[a-z0-9-]+|tokio|tokio-[a-z0-9-]+) v'
status=0

for crate in "${crates[@]}"; do
  if [ ! -d "crates/$crate" ]; then
    echo "skip  $crate (not created yet)"
    continue
  fi
  hits=$(cargo tree -p "$crate" -e normal --prefix none --no-dedupe 2>/dev/null | grep -E "$forbidden" | sort -u || true)
  if [ -n "$hits" ]; then
    echo "FAIL  $crate depends on:"
    echo "$hits" | sed 's/^/        /'
    status=1
  else
    echo "ok    $crate"
  fi
done

exit $status
