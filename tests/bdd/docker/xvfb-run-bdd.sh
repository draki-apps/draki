#!/usr/bin/env bash
set -euo pipefail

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

for _ in $(seq 1 100); do
    if [[ -S "/tmp/.X11-unix/X${DISPLAY#:}" ]]; then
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

dunst -conf /etc/dunst/dunstrc >/tmp/dunst.log 2>&1 &
DUNST_PID=$!

# Start Openbox with borderless (0,0) placement so app coordinates align 1:1 with X11 screen.
openbox --config-file /etc/xdg/openbox/rc.xml >/tmp/openbox.log 2>&1 &
OPENBOX_PID=$!
sleep 0.3

cleanup() {
    kill "$OPENBOX_PID" "$DUNST_PID" "$XVFB_PID" "${DBUS_SESSION_BUS_PID:-}" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

if [[ $# -eq 0 ]]; then
    exec bash
fi
exec "$@"
