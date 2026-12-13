#!/bin/sh
# Drives the real `rubicon check` for the EXIT-001 decision in SPEC.md and
# prints the exit code it returned.
#   usage: scripts/exit-code.sh <errors:true|false> <warnings:true|false> <strict:true|false>
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
bin="$root/target/debug/rubicon"
[ -x "$bin" ] || cargo build --quiet --manifest-path "$root/Cargo.toml"
dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
{
  printf '# Spec\n\n- **A-001** The API MUST log every request.\n  - Trace: `tests/**`\n'
  [ "$1" = true ] && printf -- '- **A-001** The API MUST log every error.\n  - Trace: `tests/**`\n'
  [ "$2" = true ] && printf -- '- **A-002** The API MUST respond quickly.\n  - Trace: `tests/**`\n'
  true
} > "$dir/spec.md"
flag=""
[ "$3" = true ] && flag="--strict"
code=0
"$bin" check "$dir/spec.md" $flag >/dev/null 2>&1 || code=$?
echo "$code"
