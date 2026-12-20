#!/usr/bin/env bash
# The probe release-targets.toml names: what `release:screencomp` has released now.
# Its answers are the ones onevcs's docs/contract.md fixes ("What a probe prints"):
#
#   exit 0, one line   the released version, as the semantic version onevcs compares
#                      (the tag without its `v`)
#   exit 0, no output  nothing is released yet
#   non-zero           not answered; the reason is on stderr
#
# onevcs runs it with PATH and HOME only, so the repository is named here rather than
# taken from a remote that may need a credential.
set -euo pipefail

readonly TARGET="release:screencomp"
readonly REPOSITORY="https://github.com/nickderobertis/screencomp"

refuse() {
  printf 'release-probe: %s\nACTION: %s\n' "$1" "$2" >&2
  exit "${3:-1}"
}

[ "$#" -eq 1 ] || refuse "expected one target id, got $#" "run 'scripts/release-probe.sh ${TARGET}'" 2
[ "$1" = "$TARGET" ] || refuse "'$1' is not a release target of this repository" "ask for ${TARGET}, the one release-targets.toml declares" 2

refs="$(GIT_TERMINAL_PROMPT=0 git ls-remote --tags --refs "$REPOSITORY" 'refs/tags/v*')" ||
  refuse "git could not read the tags of ${REPOSITORY}; its error is above" "check the network, then ask again"

# Only `vX.Y.Z` is a release: `v0` is the floating major tag.
newest="$(
  sed -nE 's#^[0-9a-f]+[[:space:]]refs/tags/v((0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2})$#\1#p' <<<"$refs" |
    sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1
)" || refuse "could not pick the newest version out of the tags; the error is above" \
  "check that sed, sort and tail are on PATH, then ask again"
[ -z "$newest" ] || printf '%s\n' "$newest"
