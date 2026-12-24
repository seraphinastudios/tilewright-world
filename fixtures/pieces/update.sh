#!/usr/bin/env bash
# Copyright 2026 Seraphina Studios
# SPDX-License-Identifier: MIT
#
# Compiles the made-up worlds of generate.py into secrets.twpack and
# plain.twpack. With --check it changes nothing and fails if they differ.
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
cd "${here}/../.."
scratch=$(mktemp -d)
trap 'rm -rf -- "${scratch}"' EXIT
for world in secrets plain; do
  options=()
  if [[ ${world} == plain ]]; then options=(--plain); fi
  python3 "${here}/generate.py" "${scratch}/${world}" ${options[@]+"${options[@]}"}
  cargo run --locked --quiet --package tilewright-cli -- compile "${scratch}/${world}" "${scratch}/out/${world}" >&2
  packs=("${scratch}/out/${world}"/*.twpack)
  if [[ ${1:-} == --check ]]; then
    if ! cmp "${packs[0]}" "${here}/${world}.twpack"; then
      echo "fixtures/pieces/${world}.twpack is not what its source compiles to; run fixtures/pieces/update.sh" >&2
      exit 1
    fi
  else
    install -m 644 "${packs[0]}" "${here}/${world}.twpack"
  fi
done
