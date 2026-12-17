#!/bin/sh
# /usr/local/lib/agesk/agents-pull.sh (run as root by agesk-agents-pull.service).
# `git pull --ff-only` in the agents repo as user agesk; reloads agesk-gateway only
# when HEAD moved (a reload restarts the bots, so a running answer is stopped).
set -eu
USER_NAME="${AGESK_USER:-agesk}"
REPO="${AGESK_AGENTS_DIR:-/home/$USER_NAME/agents}"

as_user() { runuser -u "$USER_NAME" -- "$@"; }

before=$(as_user git -C "$REPO" rev-parse HEAD)
as_user git -C "$REPO" pull --ff-only --quiet
after=$(as_user git -C "$REPO" rev-parse HEAD)

if [ "$before" != "$after" ]; then
  echo "agents updated: $before -> $after"
  systemctl reload agesk-gateway.service || true
fi
