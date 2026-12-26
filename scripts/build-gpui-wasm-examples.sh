#!/usr/bin/env bash

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

OUT_ROOT="${DRAKI_WASM_OUT_DIR:-$ROOT_DIR/website/public/wasm-examples}"
PROFILE="${DRAKI_WASM_PROFILE:-wasm-release}"

resolve_target_dir() {
  local root_dir="$1"
  printf '%s\n' "${CARGO_TARGET_DIR:-$root_dir/target}"
}

resolve_profile_dir() {
  case "$1" in
    dev|test) printf 'debug\n' ;;
    bench) printf 'release\n' ;;
    *) printf '%s\n' "$1" ;;
  esac
}

render_host_html() {
  local slug="$1"
  local title="$2"
  cat <<EOF
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <meta name="color-scheme" content="dark light" />
    <title>${title} — Draki GPUI WASM</title>
    <style>
      html, body {
        margin: 0;
        padding: 0;
        width: 100%;
        height: 100%;
        overflow: hidden;
        background: #0d0e12;
        color: #f4f4f6;
        font-family: ui-sans-serif, system-ui, -apple-system, sans-serif;
      }
      #draki-boot {
        position: fixed;
        inset: 0;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 12px;
        background: #0d0e12;
        z-index: 20;
        transition: opacity 220ms ease;
      }
      #draki-boot.hidden {
        opacity: 0;
        pointer-events: none;
      }
      .spinner {
        width: 24px;
        height: 24px;
        border-radius: 9999px;
        border: 2px solid rgba(255, 255, 255, 0.14);
        border-top-color: #e85d3f;
        animation: spin 750ms linear infinite;
      }
      @keyframes spin {
        to { transform: rotate(360deg); }
      }
      .status-title {
        font-size: 13px;
        font-weight: 600;
        letter-spacing: -0.01em;
      }
      .status-sub {
        font-size: 12px;
        color: #9ca3af;
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
      }
      .error-box {
        max-width: 440px;
        padding: 16px 18px;
        border-radius: 12px;
        border: 1px solid rgba(232, 93, 63, 0.4);
        background: rgba(232, 93, 63, 0.1);
        font-size: 12px;
        line-height: 1.55;
        color: #fecaca;
        text-align: left;
      }
    </style>
  </head>
  <body>
    <div id="draki-boot" role="status" aria-live="polite">
      <div class="spinner" aria-hidden="true"></div>
      <div class="status-title">${title}</div>
      <div class="status-sub" id="draki-boot-sub">Initializing GPUI 0.3 WebGPU / WebGL2 canvas...</div>
    </div>
    <script type="module">
      import init from './app.js';

      const bootEl = document.getElementById('draki-boot');
      const subEl = document.getElementById('draki-boot-sub');
      const slug = '${slug}';
      let settled = false;

      const observer = new MutationObserver(() => {
        const canvas = document.querySelector('canvas');
        if (canvas) {
          observer.disconnect();
          requestAnimationFrame(() => requestAnimationFrame(notifyReady));
        }
      });

      const notifyReady = () => {
        if (settled) return;
        settled = true;
        observer.disconnect();
        if (bootEl && !bootEl.classList.contains('hidden')) {
          bootEl.classList.add('hidden');
          setTimeout(() => bootEl.remove(), 260);
        }
        window.parent?.postMessage({ type: 'draki-wasm-ready', slug }, '*');
      };

      const showError = (err) => {
        if (settled) return;
        settled = true;
        observer.disconnect();
        const msg = err instanceof Error ? err.message : String(err);
        if (bootEl) {
          bootEl.innerHTML =
            '<div class="error-box"><strong>Unable to start GPUI WASM canvas</strong><br/><br/>' +
            msg.replace(/[<>&]/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;' }[c])) +
            '<br/><br/>This demo requires WebGPU or WebGL2 enabled in your browser.</div>';
        }
        window.parent?.postMessage({ type: 'draki-wasm-error', slug, message: msg }, '*');
      };

      observer.observe(document.body, { childList: true, subtree: true });

      window.addEventListener('error', (ev) => {
        if (settled) return;
        showError(ev.error || ev.message || 'Runtime error during WASM initialization');
      });

      window.addEventListener('unhandledrejection', (ev) => {
        if (settled) return;
        showError(ev.reason || 'Unhandled rejection during WASM initialization');
      });

      try {
        if (subEl) subEl.textContent = 'Downloading & compiling WebAssembly module...';
        await init();
        if (document.querySelector('canvas')) {
          requestAnimationFrame(() => requestAnimationFrame(notifyReady));
        }
      } catch (err) {
        showError(err);
      }
    </script>
  </body>
</html>
EOF
}

EXAMPLES=(
  "counter:gpui-wasm-counter:gpui_wasm_counter:Reactive State & draki_ops Workbench"
  "charts:gpui-wasm-charts:gpui_wasm_charts:GPU Telemetry, Charts & Spring Motion"
  "studio:gpui-wasm-studio:gpui_wasm_studio:Multi-Route Markdown & App Router Studio"
)

main() {
  cd "$ROOT_DIR"
  local target_dir profile_dir draki_bin wasm_target_dir
  target_dir="$(resolve_target_dir "$ROOT_DIR")"
  profile_dir="$(resolve_profile_dir "$PROFILE")"

  if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found on PATH. Install matching version via: cargo install --locked wasm-bindgen-cli --version 0.2.131" >&2
    exit 1
  fi

  echo "==> Building draki CLI"
  cargo build -p draki-cli --bin draki
  draki_bin="$target_dir/debug/draki"

  echo "==> Running TSX -> Rust GPUI codegen for WASM examples"
  for entry in "${EXAMPLES[@]}"; do
    IFS=":" read -r slug pkg _mod _title <<<"$entry"
    echo "  -> codegen examples/$pkg"
    "$draki_bin" build --codegen-only --config "examples/$pkg/draki.json"
  done

  echo "==> Compiling GPUI WASM targets (wasm32-unknown-unknown, profile=$PROFILE)"
  cargo build \
    --target wasm32-unknown-unknown \
    --profile "$PROFILE" \
    --lib \
    -p gpui-wasm-counter \
    -p gpui-wasm-charts \
    -p gpui-wasm-studio

  wasm_target_dir="$target_dir/wasm32-unknown-unknown/$profile_dir"
  mkdir -p "$OUT_ROOT"

  for entry in "${EXAMPLES[@]}"; do
    IFS=":" read -r slug pkg mod title <<<"$entry"
    local dest="$OUT_ROOT/$slug"
    rm -rf "$dest"
    mkdir -p "$dest"

    local wasm_src="$wasm_target_dir/${mod}.wasm"
    if [ ! -f "$wasm_src" ]; then
      echo "error: expected compiled wasm binary at $wasm_src" >&2
      exit 1
    fi

    echo "==> Running wasm-bindgen for $pkg -> $dest"
    wasm-bindgen \
      --target web \
      --no-typescript \
      --out-dir "$dest" \
      --out-name app \
      "$wasm_src"

    if [ "${DRAKI_WASM_OPT:-0}" = "1" ] && command -v wasm-opt >/dev/null 2>&1; then
      echo "  -> optimizing app_bg.wasm with wasm-opt -Oz"
      wasm-opt -Oz \
        --enable-bulk-memory \
        --enable-sign-ext \
        --enable-nontrapping-float-to-int \
        --enable-reference-types \
        -o "$dest/app_bg.wasm" "$dest/app_bg.wasm"
    fi

    render_host_html "$slug" "$title" >"$dest/index.html"
  done

  echo "==> GPUI WASM example bundle sizes:"
  ls -lh "$OUT_ROOT"/*/app_bg.wasm
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  set -euo pipefail
  main "$@"
fi
