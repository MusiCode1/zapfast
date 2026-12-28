#!/bin/bash
# The demo's menu before and after, and its windows, in both themes.
set -u
mkdir -p shots
export LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1 WINIT_X11_SCALE_FACTOR=2 DISPLAY=:7
export HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d)
Xvfb :7 -screen 0 4480x1700x24 > /dev/null 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
sleep 1
for theme in "" ,light; do
  name=${theme#,}
  name=${name:-dark}
  for side in before after; do
    timeout 60 ./zapfast-$side --demo --demo-page "chat-menu$theme" --demo-shot "shots/menu-$name-$side.png"
  done
  ./zapfast-after --demo --demo-page "chat-windows$theme" 2> "shots/log-$name.txt" &
  app=$!
  sleep 12
  wmctrl -lGx
  place() {
    id=$(wmctrl -l | grep "$1" | head -1 | cut -d' ' -f1)
    wmctrl -i -r "$id" -e "0,$2,40,-1,-1"
    sleep 1
  }
  place "ZapFast" 20
  place "Grace Hopper" 2420
  place "Family" 3420
  wmctrl -i -a "$(wmctrl -l | grep 'Grace Hopper' | cut -d' ' -f1)"
  sleep 2
  xdotool type --delay 40 "See you at seven"
  sleep 2
  import -window root "shots/windows-$name.png"
  import -window "$(wmctrl -l | grep 'Grace Hopper' | cut -d' ' -f1)" "shots/chat-$name.png"
  wmctrl -lGx
  kill $app
  wait $app
done
ls -la shots

# Taken again when the shortcut hint began to end before its button.
