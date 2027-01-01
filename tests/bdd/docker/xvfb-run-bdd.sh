#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

export DISPLAY="${DISPLAY:-:99}"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp/draki-runtime}"
export LIBGL_ALWAYS_SOFTWARE=1

# Force Lavapipe software Vulkan ICD so GPUI 0.3 / blade-graphics runs deterministically headless.
LVP_ICD="$(ls /usr/share/vulkan/icd.d/lvp_icd*.json 2>/dev/null | head -n 1 || true)"
if [[ -n "$LVP_ICD" ]]; then
    export VK_ICD_FILENAMES="$LVP_ICD"
    export VK_DRIVER_FILES="$LVP_ICD"
fi

mkdir -p "$XDG_RUNTIME_DIR" /tmp/.X11-unix
chmod 700 "$XDG_RUNTIME_DIR"
rm -f /tmp/draki-notifications.log

# Start virtual X11 display (1360x900 @ 96 DPI -> 1.0x logical-to-physical scale).
SCREEN_GEOM="${DRAKI_BDD_SCREEN:-1360x900x24}"
Xvfb "$DISPLAY" -screen 0 "$SCREEN_GEOM" -dpi 96 -ac -nolisten tcp >/tmp/xvfb.log 2>&1 &
XVFB_PID=$!

# Strip the leading ':' and any trailing '.<screen>' suffix (e.g. ':99.0' -> '99').
DISPLAY_NUM="${DISPLAY#:}"
DISPLAY_NUM="${DISPLAY_NUM%%.*}"
for _ in $(seq 1 100); do
    if [[ -S "/tmp/.X11-unix/X${DISPLAY_NUM}" ]]; then
        break
    fi
    if ! kill -0 "$XVFB_PID" 2>/dev/null; then
        cat /tmp/xvfb.log >&2
        exit 1
    fi
    sleep 0.1
done

# Start isolated D-Bus session bus + dunst notification recorder.
eval "$(dbus-launch --sh-syntax)"
export DBUS_SESSION_BUS_ADDRESS DBUS_SESSION_BUS_PID

DUNST_CONF="/etc/dunst/dunstrc"
TEMP_DUNST_CONF=""
if [[ ! -f "$DUNST_CONF" && -f "$SCRIPT_DIR/dunst/record-notification.sh" ]]; then
    chmod 0755 "$SCRIPT_DIR/dunst/record-notification.sh" || true
    TEMP_DUNST_CONF="$(mktemp /tmp/draki-dunstrc.XXXXXX)"
    cat >"$TEMP_DUNST_CONF" <<EOF
[global]
timeout = 1

[draki]
script = $SCRIPT_DIR/dunst/record-notification.sh
EOF
    DUNST_CONF="$TEMP_DUNST_CONF"
fi

dunst -conf "$DUNST_CONF" >/tmp/dunst.log 2>&1 &
DUNST_PID=$!

# Start Openbox with borderless (0,0) placement so app coordinates align 1:1 with X11 screen.
OPENBOX_CONF="/etc/xdg/openbox/rc.xml"
if [[ -f "$SCRIPT_DIR/openbox-rc.xml" ]]; then
    OPENBOX_CONF="$SCRIPT_DIR/openbox-rc.xml"
fi
openbox --config-file "$OPENBOX_CONF" >/tmp/openbox.log 2>&1 &
OPENBOX_PID=$!

# Wait (up to ~3s) for Openbox to publish _NET_SUPPORTING_WM_CHECK instead of a blind sleep.
OPENBOX_READY=0
for _ in $(seq 1 30); do
    if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q "window id"; then
        OPENBOX_READY=1
        break
    fi
    if ! kill -0 "$OPENBOX_PID" 2>/dev/null; then
        cat /tmp/openbox.log >&2 || true
        exit 1
    fi
    sleep 0.1
done
if [[ "$OPENBOX_READY" -ne 1 ]]; then
    echo "[draki-bdd] warning: Openbox did not publish _NET_SUPPORTING_WM_CHECK within 3s" >&2
fi

cleanup() {
    kill "$OPENBOX_PID" "$DUNST_PID" "$XVFB_PID" "${DBUS_SESSION_BUS_PID:-}" 2>/dev/null || true
    if [[ -n "$TEMP_DUNST_CONF" ]]; then
        rm -f "$TEMP_DUNST_CONF"
    fi
}
trap cleanup EXIT INT TERM

if [[ $# -eq 0 ]]; then
    exec bash
fi
exec "$@"
