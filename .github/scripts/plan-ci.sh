#!/usr/bin/env bash
# PR paths are NUL-delimited. All other events get the full test and audit suite.
set -euo pipefail
native=true
audit=true
package=false

if [[ "$GITHUB_EVENT_NAME" == pull_request ]]; then
  native=false
  audit=false
  while IFS= read -r -d '' path; do
    case "$path" in
      docs/*) continue ;;
      */*) ;;
      *.md) continue ;;
    esac
    native=true
    case "$path" in
      Cargo.toml|*/Cargo.toml|Cargo.lock|.cargo/*|deny.toml|.github/*) audit=true ;;
    esac
    case "$path" in
      build.rs|packaging/*|assets/icons/*|crates/xtask/*|.github/actions/*|.github/scripts/*|\
      .github/workflows/ci.yml|.github/workflows/release.yml) package=true ;;
    esac
  done
elif [[ -n "${RELEASE_VERSION:-}" ]]; then
  package=true
fi

printf 'native=%s\naudit=%s\npackage=%s\n' "$native" "$audit" "$package"
