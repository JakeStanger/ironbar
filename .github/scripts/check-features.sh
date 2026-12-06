#!/usr/bin/env bash
# DISCLAIMER: I *HATE* Bash, but luckily Claude quite likes it.
# This script is AI written, human-reviewed.
#
# Checks each feature flag of one shard on its own: `cargo check --no-default-features --features <f>`.
#
# Usage: check-features.sh <shard>/<total>
#
# The feature list and partitioning come from cargo-hack, so new features in Cargo.toml are picked up automatically.
# Each feature runs separately (rather than `cargo hack --keep-going`) so failures can be reported per feature.
#
# Writes to $OUT_DIR (default: feature-results):
#   failed.txt     one failed feature per line
#   timings.tsv    feature, status, seconds
#   logs/<f>.log   compiler output for each failed feature

set -uo pipefail

partition="${1:?usage: check-features.sh <shard>/<total>}"
out="${OUT_DIR:-feature-results}"

mkdir -p "$out/logs"
: >"$out/failed.txt"
: >"$out/timings.tsv"

if ! [[ "$partition" =~ ^([0-9]+)/([0-9]+)$ ]] || ((BASH_REMATCH[1] < 1 || BASH_REMATCH[1] > BASH_REMATCH[2])); then
  echo "::error::invalid shard '$partition', expected <shard>/<total>"
  exit 2
fi
shard="${BASH_REMATCH[1]}"
total="${BASH_REMATCH[2]}"

# `default` is covered by Build & Test, `--all-features` by Clippy (all features).
# `config` and `music` are base features that intentionally fail without a sub-feature (eg `config+json`).
# An empty entry is the bare `--no-default-features` build.
mapfile -t all_features < <(
  cargo hack check --each-feature \
    --exclude-all-features \
    --exclude-features default,battery.test,config,music \
    --print-command-list 2>/dev/null |
    sed -n 's/.*--no-default-features\( --features \([^ ]*\)\)\{0,1\}$/\2/p'
)

if [ "${#all_features[@]}" -eq 0 ]; then
  echo "::error::cargo-hack returned no features"
  exit 1
fi

# Contiguous chunks rather than round-robin: the list is sorted, so related
# features (`workspaces+*`, `keyboard+*`) land in the same shard and share
# compiled dependencies. (cargo-hack's own `--partition` is not used because
# `--print-command-list` ignores the end of the partition in 0.6.x.)
chunk=$(((${#all_features[@]} + total - 1) / total))
features=("${all_features[@]:$(((shard - 1) * chunk)):$chunk}")

echo "Shard $partition: ${#features[@]} of ${#all_features[@]} feature sets"
for f in "${features[@]}"; do echo "  ${f:-(none)}"; done

for feature in "${features[@]}"; do
  if [ -z "$feature" ]; then
    label='(none)'
    args=(--no-default-features)
  else
    label="$feature"
    args=(--no-default-features --features "$feature")
  fi

  echo "::group::$label"
  start=$SECONDS
  log="$out/logs/${label}.log"

  if cargo check "${args[@]}" 2>&1 | tee "$log"; then
    status=pass
    rm "$log"
  else
    status=fail
    echo "$label" >>"$out/failed.txt"
  fi

  echo "::endgroup::"
  elapsed=$((SECONDS - start))
  printf '%s\t%s\t%s\n' "$label" "$status" "$elapsed" >>"$out/timings.tsv"

  if [ "$status" = fail ]; then
    # Annotation properties cannot contain ':' or ',' unescaped.
    echo "::error title=Feature check failed (${label})::cargo check ${args[*]}"
  fi
done

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo "### Feature checks, shard $partition"
    echo
    echo "| Feature | Result | Time |"
    echo "| --- | --- | --- |"
    while IFS=$'\t' read -r f s t; do
      [ "$s" = pass ] && icon='✅' || icon='❌'
      echo "| \`$f\` | $icon | ${t}s |"
    done <"$out/timings.tsv"
  } >>"$GITHUB_STEP_SUMMARY"
fi

if [ -s "$out/failed.txt" ]; then
  echo "Failed features:"
  sed 's/^/  /' "$out/failed.txt"
  exit 1
fi
