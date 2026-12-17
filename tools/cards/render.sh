#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Offscreen Qt QML card renderer wrapper.
# Usage: tools/cards/render.sh <card-payload.json>
#
# Uses the same `qml` binary + offscreen env as `$BUILD_ROOT/pioneers-render/render.sh`
# on the Mac mini, and auto-discovers Qt in PATH or `/nix/store` when env vars aren't pre-set.
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
QML_FILE="$SCRIPT_DIR/Card.qml"
JSON_PATH=${1:-}

if [ -z "$JSON_PATH" ] || [ ! -f "$JSON_PATH" ]; then
  echo "Usage: $0 <card-payload.json>" >&2
  exit 2
fi

# Optionally source Mini render env override if provided (e.g. CARDS_QT_ENV=/path/to/qt-env.sh).
if [ -n "${CARDS_QT_ENV:-}" ] && [ -f "$CARDS_QT_ENV" ]; then
  # shellcheck disable=SC1090
  source "$CARDS_QT_ENV"
fi

# Locate `qml` binary: explicit QML_BIN -> PATH (`qml` / `qml6`) -> $BUILD_ROOT render env -> /nix/store.
QML_BIN=${QML_BIN:-}
if [ -z "$QML_BIN" ]; then
  if command -v qml >/dev/null 2>&1; then
    QML_BIN=$(command -v qml)
  elif command -v qml6 >/dev/null 2>&1; then
    QML_BIN=$(command -v qml6)
  elif [ -f "$BUILD_ROOT/pioneers-render/render.sh" ]; then
    # Extract QML binary path from the Mini's render script if present.
    MINI_QML=$(grep -oE '/[^"'\'' ]+/bin/qml6?' $BUILD_ROOT/pioneers-render/render.sh | head -1 || true)
    if [ -n "$MINI_QML" ] && [ -x "$MINI_QML" ]; then
      QML_BIN="$MINI_QML"
    fi
  fi
fi

# Fallback: Nix store Qt 6 (macOS / Linux dev & Mini Nix environments).
if [ -z "$QML_BIN" ] && [ -d /nix/store ]; then
  for cand in /nix/store/*-qtdeclarative-*/bin/qml; do
    if [ -x "$cand" ]; then
      QML_BIN="$cand"
      break
    fi
  done
fi

if [ -z "$QML_BIN" ] || [ ! -x "$QML_BIN" ]; then
  echo "render.sh: Qt 'qml' binary not found. Set QML_BIN (and QT_PLUGIN_PATH / QML2_IMPORT_PATH if needed)." >&2
  exit 127
fi

# Auto-populate QT_PLUGIN_PATH and QML2_IMPORT_PATH when using a nix-store Qt build and not already set.
if [[ "$QML_BIN" == /nix/store/* ]]; then
  QTDECL_ROOT=$(cd "$(dirname "$QML_BIN")/.." && pwd)
  if [ -z "${QML2_IMPORT_PATH:-}" ] && [ -d "$QTDECL_ROOT/lib/qt-6/qml" ]; then
    export QML2_IMPORT_PATH="$QTDECL_ROOT/lib/qt-6/qml"
  fi
  if [ -z "${QT_PLUGIN_PATH:-}" ]; then
    PLUGINS=""
    if [ -d "$QTDECL_ROOT/lib/qt-6/plugins" ]; then
      PLUGINS="$QTDECL_ROOT/lib/qt-6/plugins"
    fi
    for qbase in /nix/store/*-qtbase-*/lib/qt-6/plugins; do
      if [ -d "$qbase" ] && [ -d "$qbase/platforms" ]; then
        PLUGINS="${PLUGINS:+$PLUGINS:}$qbase"
        break
      fi
    done
    if [ -n "$PLUGINS" ]; then
      export QT_PLUGIN_PATH="$PLUGINS"
    fi
  fi
fi

export QT_QPA_PLATFORM=${QT_QPA_PLATFORM:-offscreen}
export QT_QUICK_BACKEND=${QT_QUICK_BACKEND:-software}
export QML_XHR_ALLOW_FILE_READ=1

exec "$QML_BIN" "$QML_FILE" -- "$JSON_PATH"
