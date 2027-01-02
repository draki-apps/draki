#!/usr/bin/env bash

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

OUT_ROOT="${DRAKI_WASM_OUT_DIR:-$ROOT_DIR/website/public/wasm-examples}"
PROFILE="${DRAKI_WASM_PROFILE:-wasm-release}"
WASM_OPT_MODE="${DRAKI_WASM_OPT:-auto}"
STAGE_ROOT=""

cleanup_stage_root() {
  if [ -n "${STAGE_ROOT:-}" ]; then
    rm -rf "$STAGE_ROOT"
    STAGE_ROOT=""
  fi
}

setup_stage_root() {
  local tmp_base="${TMPDIR:-/tmp}"
  STAGE_ROOT="$(mktemp -d "${tmp_base%/}/draki-wasm-examples.XXXXXX")"
  trap cleanup_stage_root EXIT
}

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

wasm_opt_disabled() {
  local mode="${1:-${DRAKI_WASM_OPT:-auto}}"
  case "$mode" in
    0|false|FALSE|False|off|OFF|no|NO) return 0 ;;
    *) return 1 ;;
  esac
}

strip_wasm_debug_custom_sections() {
  local input_wasm="$1"
  local output_wasm="$2"
  local stage_dir="$3"

  if ! command -v node >/dev/null 2>&1; then
    return 1
  fi

  local strip_stage="$stage_dir/app_bg.strip.wasm"
  rm -f "$strip_stage"

  if node - "$input_wasm" "$strip_stage" <<'NODE' 2>/dev/null
const fs = require("node:fs");
const args = process.argv.slice(process.argv[1] === "-" ? 2 : 1);
const [inPath, outPath] = args;
const buf = fs.readFileSync(inPath);
if (buf.length < 8 || buf.readUInt32BE(0) !== 0x0061736d || buf.readUInt32LE(4) !== 1) {
  process.exit(2);
}
const readU32Leb = (p) => {
  let val = 0, shift = 0, count = 0;
  while (p < buf.length && count < 5) {
    const b = buf[p++];
    val |= (b & 0x7f) << shift;
    count++;
    if ((b & 0x80) === 0) return [val >>> 0, p];
    shift += 7;
  }
  throw new Error("invalid leb128");
};
const chunks = [buf.subarray(0, 8)];
let pos = 8;
let stripped = false;
while (pos < buf.length) {
  const secStart = pos;
  const id = buf[pos++];
  const [secLen, payloadPos] = readU32Leb(pos);
  const secEnd = payloadPos + secLen;
  if (secEnd > buf.length) throw new Error("truncated wasm section");
  let drop = false;
  if (id === 0) {
    const [nameLen, namePos] = readU32Leb(payloadPos);
    const nameEnd = namePos + nameLen;
    if (nameEnd > secEnd) throw new Error("invalid custom section name");
    const name = buf.subarray(namePos, nameEnd).toString("utf8");
    if (name === "name" || name === "producers" || name.startsWith(".debug_")) {
      drop = true;
      stripped = true;
    }
  }
  if (!drop) chunks.push(buf.subarray(secStart, secEnd));
  pos = secEnd;
}
if (!stripped) process.exit(3);
const out = Buffer.concat(chunks);
if (!WebAssembly.validate(out)) process.exit(4);
fs.writeFileSync(outPath, out);
NODE
  then
    if [ -s "$strip_stage" ]; then
      cp "$strip_stage" "$output_wasm"
      rm -f "$strip_stage"
      return 0
    fi
  fi

  rm -f "$strip_stage"
  return 1
}

optimize_wasm_binary() {
  local input_wasm="$1"
  local output_wasm="$2"
  local stage_dir="$3"

  if wasm_opt_disabled "${DRAKI_WASM_OPT:-$WASM_OPT_MODE}"; then
    cp "$input_wasm" "$output_wasm"
    return 0
  fi

  if command -v wasm-opt >/dev/null 2>&1; then
    local opt_stage="$stage_dir/app_bg.opt.wasm"
    rm -f "$opt_stage"

    local common_flags=(
      -Oz
      --strip-debug
      --strip-producers
      --enable-bulk-memory
      --enable-sign-ext
      --enable-nontrapping-float-to-int
      --enable-reference-types
      --enable-multivalue
      --enable-mutable-globals
    )

    if wasm-opt "${common_flags[@]}" --strip-dwarf --enable-bulk-memory-opt -o "$opt_stage" "$input_wasm" 2>/dev/null \
      || wasm-opt "${common_flags[@]}" -o "$opt_stage" "$input_wasm" 2>/dev/null \
      || wasm-opt -Oz --all-features --strip-debug --strip-producers -o "$opt_stage" "$input_wasm" 2>/dev/null; then
      if [ -s "$opt_stage" ]; then
        cp "$opt_stage" "$output_wasm"
        rm -f "$opt_stage"
        return 0
      fi
    fi

    rm -f "$opt_stage"
    echo "warning: wasm-opt failed for $input_wasm; falling back to custom-section strip" >&2
  fi

  if strip_wasm_debug_custom_sections "$input_wasm" "$output_wasm" "$stage_dir"; then
    return 0
  fi

  cp "$input_wasm" "$output_wasm"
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
  local target_dir draki_bin
  target_dir="$(resolve_target_dir "$ROOT_DIR")"

  if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found on PATH. Install matching version via: cargo install --locked wasm-bindgen-cli --version 0.2.131" >&2
    exit 1
  fi

  if wasm_opt_disabled "$WASM_OPT_MODE"; then
    echo "==> wasm-opt disabled via DRAKI_WASM_OPT=$WASM_OPT_MODE"
  elif command -v wasm-opt >/dev/null 2>&1; then
    echo "==> wasm-opt detected ($(command -v wasm-opt)); optional -Oz post-pass enabled"
  else
    echo "==> wasm-opt not found on PATH; skipping optional -Oz post-pass"
  fi

  echo "==> Building draki CLI"
  cargo build -p draki-cli --bin draki
  draki_bin="$target_dir/debug/draki"

  setup_stage_root

  mkdir -p "$OUT_ROOT"

  for entry in "${EXAMPLES[@]}"; do
    IFS=":" read -r slug pkg mod title <<<"$entry"
    local stage_dir="$STAGE_ROOT/$slug"
    local dest="$OUT_ROOT/$slug"
    rm -rf "$dest"
    mkdir -p "$dest"

    echo "==> Bundling GPUI WASM example examples/$pkg (profile=$PROFILE) -> $dest"
    "$draki_bin" bundle \
      --config "examples/$pkg/draki.json" \
      --target wasm \
      --profile "$PROFILE" \
      --out-dir "$stage_dir"

    local bundled_js="$stage_dir/wasm/${mod}.js"
    local bundled_wasm="$stage_dir/wasm/${mod}_bg.wasm"
    if [ ! -f "$bundled_js" ] || [ ! -f "$bundled_wasm" ]; then
      echo "error: expected draki bundle wasm outputs at $bundled_js and $bundled_wasm" >&2
      exit 1
    fi

    sed "s/${mod}_bg\\.wasm/app_bg.wasm/g" "$bundled_js" >"$dest/app.js"
    optimize_wasm_binary "$bundled_wasm" "$dest/app_bg.wasm" "$stage_dir"
    for extra_asset in icon-192.png icon-512.png manifest.json; do
      if [ -f "$stage_dir/wasm/$extra_asset" ]; then
        cp "$stage_dir/wasm/$extra_asset" "$dest/$extra_asset"
      fi
    done

    render_host_html "$slug" "$title" >"$dest/index.html"
  done

  echo "==> GPUI WASM example bundle sizes:"
  ls -lh "$OUT_ROOT"/*/app_bg.wasm
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  set -euo pipefail
  main "$@"
fi
