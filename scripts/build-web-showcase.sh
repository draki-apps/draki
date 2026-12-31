#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
EXAMPLE_DIR="$ROOT_DIR/examples/showcase-web"
OUT_DIR="${DRAKI_WEB_SHOWCASE_OUT_DIR:-$EXAMPLE_DIR/dist}"
PROFILE="${DRAKI_WEB_SHOWCASE_PROFILE:-dev}"

resolve_target_dir() {
  printf '%s\n' "${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
}

resolve_profile_dir() {
  case "$1" in
    dev|test) printf 'debug\n' ;;
    bench) printf 'release\n' ;;
    *) printf '%s\n' "$1" ;;
  esac
}

write_index_html() {
  local dest="$1"
  cat >"$dest" <<'EOF'
<!doctype html>
<html lang="en" data-theme="dark">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <meta name="color-scheme" content="dark light" />
    <title>Draki Web/WASM Showcase</title>
    <style id="draki-web-base">
      *, *::before, *::after { box-sizing: border-box; }
      html, body {
        margin: 0;
        padding: 0;
        min-height: 100%;
        background: #09090b;
        color: #f4f4f5;
        --draki-editor-caret: #f4f4f5;
        font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
      }
      html[data-theme="light"], html[data-theme="light"] body {
        background: #ffffff;
        color: #09090b;
        --draki-editor-caret: #09090b;
      }
    </style>
  </head>
  <body>
    <div id="app"></div>
    <script type="module">
      import init, { mount_showcase } from './app.js';

      window.__drakiWebReady = false;
      window.__drakiWebError = null;
      try {
        await init();
        mount_showcase('app', false);
        window.__drakiWebReady = true;
      } catch (err) {
        window.__drakiWebError = err instanceof Error ? err.message : String(err);
        throw err;
      }
    </script>
  </body>
</html>
EOF
}

write_ssr_html() {
  local dest="$1"
  local html_file="$2"
  local css_file="$3"

  {
    cat <<'EOF'
<!doctype html>
<html lang="en" data-theme="dark">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <meta name="color-scheme" content="dark light" />
    <title>Draki Web/WASM Showcase (SSR Hydration)</title>
    <style id="draki-web-base">
      *, *::before, *::after { box-sizing: border-box; }
      html, body {
        margin: 0;
        padding: 0;
        min-height: 100%;
        background: #09090b;
        color: #f4f4f5;
        --draki-editor-caret: #f4f4f5;
        font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
      }
      html[data-theme="light"], html[data-theme="light"] body {
        background: #ffffff;
        color: #09090b;
        --draki-editor-caret: #09090b;
      }
    </style>
EOF
    printf '    <style id="draki-web-styles" data-draki-styles="true">'
    cat "$css_file"
    printf '</style>\n'
    cat <<'EOF'
  </head>
  <body>
EOF
    printf '    <div id="app">'
    cat "$html_file"
    printf '</div>\n'
    cat <<'EOF'
    <script type="module">
      import init, { mount_showcase } from './app.js';

      window.__drakiWebReady = false;
      window.__drakiWebError = null;
      window.__drakiSsrInitialNodes = Object.fromEntries(
        Array.from(document.querySelectorAll('[data-testid]')).map((el) => [
          el.getAttribute('data-testid'),
          el,
        ]),
      );
      window.__drakiSsrInitialNode = window.__drakiSsrInitialNodes['counter-value'] ?? null;
      try {
        await init();
        mount_showcase('app', true);
        window.__drakiWebReady = true;
      } catch (err) {
        window.__drakiWebError = err instanceof Error ? err.message : String(err);
        throw err;
      }
    </script>
  </body>
</html>
EOF
  } >"$dest"
}

main() {
  cd "$ROOT_DIR"

  if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found on PATH." >&2
    exit 1
  fi

  local target_dir profile_dir wasm_path
  target_dir="$(resolve_target_dir)"
  profile_dir="$(resolve_profile_dir "$PROFILE")"
  wasm_path="$target_dir/wasm32-unknown-unknown/$profile_dir/showcase_web.wasm"

  echo "==> Running TSX -> Rust Web codegen for examples/showcase-web"
  cargo run -p draki-cli --bin draki -- build --codegen-only --config examples/showcase-web/draki.json

  echo "==> Building showcase-web WASM bundle (profile=$PROFILE)"
  cargo build -p showcase-web --lib --target wasm32-unknown-unknown --profile "$PROFILE"

  if [ ! -f "$wasm_path" ]; then
    echo "error: expected compiled wasm binary at $wasm_path" >&2
    exit 1
  fi

  rm -rf "$OUT_DIR"
  mkdir -p "$OUT_DIR"

  echo "==> Running wasm-bindgen -> $OUT_DIR"
  wasm-bindgen \
    --target web \
    --no-typescript \
    --out-dir "$OUT_DIR" \
    --out-name app \
    "$wasm_path"

  echo "==> Rendering genuine SSR HTML + scoped CSS via ssr_snapshot"
  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "${TMP_DIR:-}"' EXIT
  local html_tmp css_tmp
  html_tmp="$TMP_DIR/ssr.html.part"
  css_tmp="$TMP_DIR/ssr.css.part"

  cargo run -p showcase-web --bin ssr_snapshot -- --html >"$html_tmp"
  cargo run -p showcase-web --bin ssr_snapshot -- --css >"$css_tmp"

  echo "==> Writing $OUT_DIR/index.html and $OUT_DIR/ssr.html"
  write_index_html "$OUT_DIR/index.html"
  write_ssr_html "$OUT_DIR/ssr.html" "$html_tmp" "$css_tmp"

  echo "==> Built Web showcase artifacts:"
  ls -lh "$OUT_DIR"/app.js "$OUT_DIR"/app_bg.wasm "$OUT_DIR"/index.html "$OUT_DIR"/ssr.html
}

main "$@"
