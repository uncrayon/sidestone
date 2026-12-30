#!/bin/bash
# Installs a Mac package as a person does, opens it and plays: two people who both blunder, then a game against
# the engine. Needs a Mac without Sidestone, and leaves pictures and the texts on the screen behind.
#   scripts/check-window.sh <disk image> <folder with the strong and the human network> <folder for the pictures>
set -uo pipefail
dmg=${1:?name the disk image} nets=${2:?name the folder with the networks} out=${3:?name a folder for the pictures}
id=io.github.uncrayon.sidestone app=/Applications/Sidestone.app data="$HOME/Library/Application Support/$id"
[ ! -e "$app" ] && [ ! -e "$data" ] || { echo "check-window: Sidestone is already on this computer" >&2; exit 1; }
work=$(mktemp -d); mkdir -p "$out"; failed=0
swiftc -suppress-warnings -o "$work/ui" "$(dirname "$0")/mac-window.swift" || exit 1

ui() { "$work/ui" "$@"; }
wrong() { echo "::error::$1"; failed=1; screencapture -x "$out/wrong-$SECONDS.png"; }
press() { ui press "$1" || wrong "There is no button \"$1\"."; sleep 2; }
# sees <seconds> <picture> <text>...: waits until every text is on the screen, then takes a picture.
sees() {
  local end=$((SECONDS + $1)) start=$SECONDS name=$2 text missing; shift 2
  while :; do
    ui list >"$out/$name.txt"; missing=
    for text in "$@"; do grep -F -- "$text" "$out/$name.txt" >/dev/null || missing=$text; done
    [ -n "$missing" ] && [ $SECONDS -lt $end ] || break
    sleep 1
  done
  screencapture -x "$out/$name.png"
  if [ -n "$missing" ]; then wrong "$name: \"$missing\" is not on the screen."; else echo "$name: there after $((SECONDS - start)) s"; fi
}

# As if a browser had fetched it, so that Gatekeeper has something to judge.
hdiutil attach -nobrowse -readonly -mountpoint "$work/image" "$dmg" >/dev/null && cp -R "$work/image/Sidestone.app" "$app"
hdiutil detach "$work/image" >/dev/null
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$app"
if xcrun stapler validate "$app" >/dev/null 2>&1; then
  spctl --assess --type execute -vv "$app" || wrong "Gatekeeper refuses the app."
else
  echo "Not notarized, so Gatekeeper is not asked."
fi
# Nobody is here to press Open in the first dialog.
xattr -dr com.apple.quarantine "$app"

mkdir -p "$data/engine/networks"; cp "$nets"/*.bin.gz "$data/engine/networks/"
open "$app"
sees 40 1-start "New game"
ui fits || wrong "The window does not fit on the screen."

press "New game"; press "Another person here"; press "9×9"; press "Start game"
for point in E5 C5 A1 J9; do ui play $point; sleep 1; done
sees 90 2-two-people "Move 4, White J9" "Blunder" "Black played A1" "White played J9" "Take back both moves"
press "Hint"; sees 60 3-hint "Next hint: the idea"
press "Resign for Black"; press "Resign"; press "Review"
sees 90 4-review "A1" "J9" "Walk through the game"

press "Board"; press "New game"; press "Sidestone"; press "9×9"; press "Start game"
ui play E5
sees 90 5-engine-answers "Move 2, White"

pgrep -x sidestone >/dev/null || wrong "The app has stopped."
osascript -e "tell application id \"$id\" to quit"; sleep 8
if pgrep -f sidestone-katago >/dev/null; then wrong "An engine still runs after the app was closed."; fi
exit $failed
