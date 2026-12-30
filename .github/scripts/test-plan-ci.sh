#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

check_plan() {
  local expected actual
  expected=$(printf 'native=%s\naudit=%s\npackage=%s' "$1" "$2" "$3")
  shift 3
  actual=$(printf '%s\0' "$@" | bash plan-ci.sh)
  if [[ "$actual" != "$expected" ]]; then
    printf 'Unexpected plan for %s (%s)\n%s\n' "$GITHUB_EVENT_NAME" "$*" "$actual" >&2
    exit 1
  fi
}

export GITHUB_EVENT_NAME=pull_request RELEASE_VERSION=''
check_plan false false false README.md docs/windows.md
check_plan true false false docs/windows.md src/main.rs
check_plan true false false $'src/file\nname.md'
check_plan true true false crates/switch-core/Cargo.toml
check_plan true true false Cargo.lock
check_plan true false true packaging/windows.wxs
check_plan true false true crates/xtask/src/main.rs
check_plan true true true .github/workflows/release.yml
check_plan true true true assets/icons/orbit.svg deny.toml
for GITHUB_EVENT_NAME in push workflow_dispatch merge_group; do
  check_plan true true false README.md
done
for GITHUB_EVENT_NAME in push workflow_dispatch; do
  RELEASE_VERSION=1.0.0-beta.1 check_plan true true true README.md
done
