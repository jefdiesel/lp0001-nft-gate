#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
# Logos Pioneers 0.7.0 ships its `pioneers` helper inside the app package (qml/bundled/pioneers),
# like Names Wallet ships names-lez04: no separate "pioneers-tools" download. The app sends the
# file's path and SHA-256 (BUNDLED_HELPER in qml/pioneers_ui.mjs) to the core, which checks the
# bytes before putting them in place. "Install proving tools" then only fetches the shared prover.
#
#   sh tools/bundle-helper.sh put <helper binary>   copy it to qml/bundled/pioneers and write its
#                                                  SHA-256 into qml/pioneers_ui.mjs
#   sh tools/bundle-helper.sh check <app .lgx>      every variant's packaged helper must match the
#                                                  SHA-256 in that variant's pioneers_ui.mjs
#                                                  (exit 3 and the packaged SHA-256 if not)
#   sh tools/bundle-helper.sh reset                 remove the copy, put the placeholder back
#
# Build order (Mac on a maintainer's Mac, Linux in .github/workflows/lgx.yml): build pioneers-cli from this
# tree, `put` it, build the app package, `check` it. If packaging changed the binary (`check`
# exits 3), `put` the packaged file and build again, as Names does.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DIR=$ROOT/miniapp/basecamp/qml/bundled
UI=$ROOT/miniapp/basecamp/qml/pioneers_ui.mjs
sha() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}
set_sha() {
  NEW_SHA="$1" perl -pi -e 's/(export var BUNDLED_HELPER = \{ file: "pioneers", sha256: ")[^"]*(" \})/$1$ENV{NEW_SHA}$2/' "$UI"
  grep -q "BUNDLED_HELPER = { file: \"pioneers\", sha256: \"$1\" }" "$UI" || { echo "could not write the checksum into $UI" >&2; exit 1; }
}
case "${1:-}" in
  put)
    src="${2:?usage: put <helper binary>}"
    ver=$("$src" --version 2>/dev/null || true)
    case "$ver" in
      "pioneers-cli "*) ;;
      *) echo "$src isn't the pioneers helper (--version: \"$ver\")" >&2; exit 1 ;;
    esac
    mkdir -p "$DIR"
    cp "$src" "$DIR/pioneers.tmp"
    chmod 755 "$DIR/pioneers.tmp"
    mv -f "$DIR/pioneers.tmp" "$DIR/pioneers"
    s=$(sha "$DIR/pioneers")
    set_sha "$s"
    echo "bundled $ver: $s"
    ;;
  check)
    lgx="${2:?usage: check <app .lgx>}"
    list=$(tar tzf "$lgx" | grep 'qml/bundled/pioneers$' || true)
    [ -n "$list" ] || { echo "no qml/bundled/pioneers in $lgx" >&2; exit 2; }
    bad=0
    for p in $list; do
      ui="${p%bundled/pioneers}pioneers_ui.mjs"
      got=$(tar xzOf "$lgx" "$p" | { if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi; } | cut -d' ' -f1)
      mjs=$(tar xzOf "$lgx" "$ui")
      if case "$mjs" in *"sha256: \"$got\""*) true ;; *) false ;; esac; then
        echo "ok $p $got"
      else
        echo "MISMATCH $p: packaged $got isn't the SHA-256 in $ui" >&2
        echo "$got"
        bad=1
      fi
    done
    [ "$bad" -eq 0 ] || exit 3
    ;;
  reset)
    rm -rf "$DIR"
    set_sha "@HELPER_SHA256@"
    echo "reset"
    ;;
  *)
    echo "usage: sh tools/bundle-helper.sh put <helper binary> | check <app .lgx> | reset" >&2
    exit 2
    ;;
esac
