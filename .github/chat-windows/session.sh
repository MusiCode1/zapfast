#!/bin/bash
# Runs desk.py inside a session of its own: session.sh <desk> <binary>
set -u
here=$(cd "$(dirname "$0")" && pwd)
desk=$1 binary=$2
export DESK=$PWD/desk-$desk
rm -rf "$DESK" && mkdir -p "$DESK"
export XDG_RUNTIME_DIR=$(mktemp -d) LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1
export HOME=$(mktemp -d)
chmod 700 "$XDG_RUNTIME_DIR"
unset DISPLAY WAYLAND_DISPLAY

inside() {
  python3 "$here/bus.py" > "$DESK/bus.log" 2>&1 &
  for _ in $(seq 50); do [ -e "$DESK/bus-ready" ] && break; sleep 0.1; done
  case $desk in
    x11)
      Xvfb :7 -screen 0 1600x1000x24 > "$DESK/server.log" 2>&1 &
      export DISPLAY=:7
      sleep 2
      openbox > "$DESK/wm.log" 2>&1 &
      ;;
    sway)
      export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
      printf '%s\n' 'output HEADLESS-1 resolution 1600x1000' 'focus_on_window_activation focus' > "$DESK/sway.conf"
      sway -c "$DESK/sway.conf" > "$DESK/server.log" 2>&1 &
      ;;
    gnome)
      gnome-shell --headless --unsafe-mode --no-x11 --virtual-monitor 1600x1000 --wayland-display=desk-0 > "$DESK/server.log" 2>&1 &
      ;;
    kwin)
      export KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1
      kwin_wayland --virtual --width 1600 --height 1000 --no-lockscreen --socket desk-0 > "$DESK/server.log" 2>&1 &
      ;;
  esac
  sleep 6
  if [ "$desk" != x11 ]; then
    for socket in "$XDG_RUNTIME_DIR"/desk-0 "$XDG_RUNTIME_DIR"/wayland-[0-9]; do
      [ -S "$socket" ] && export WAYLAND_DISPLAY=$(basename "$socket") && break
    done
    echo "wayland: ${WAYLAND_DISPLAY-none}"
  fi
  if [ "$desk" = sway ]; then
    export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.* | head -1)
  fi
  if [ "$desk" = gnome ]; then
    gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
      --method org.gnome.Shell.Eval 'Main.overview.hide(); 1'
  fi
  timeout 240 python3 "$here/desk.py" "$desk" "$binary"
  kill $(jobs -p) 2> /dev/null
}
export -f inside
export here desk binary
dbus-run-session -- bash -c inside 2>&1 | tee "$DESK/result.txt"
tail -40 "$DESK"/server.log
# The test's last line, so this also fails when it did not get that far.
grep -q 'when they were painted: 0$' "$DESK/result.txt"
