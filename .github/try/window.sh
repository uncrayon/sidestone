#!/bin/bash
# Installs the app as a person does, opens it and plays. Pictures and the texts on the screen go to shots/.
set -uo pipefail
mkdir -p shots; swiftc -O -o "$RUNNER_TEMP/ax" .github/try/ax.swift 2>&1 | grep error
ax() { "$RUNNER_TEMP/ax" "$@"; }
shot() { screencapture -x "shots/$1.png"; ax list >"shots/$1.txt" 2>&1; echo "== $1: $(wc -l <"shots/$1.txt") lines"; }
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
for dir in /opt/homebrew /usr/local/Cellar /usr/local/opt /usr/local/bin /usr/local/lib; do [ ! -d "$dir" ] || sudo mv "$dir" "$dir.away"; done
sw_vers; sysctl -n machdep.cpu.brand_string
# As if a browser had fetched it, so that Gatekeeper looks at it.
for dmg in packages/*.dmg; do xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$dmg"; done
hdiutil attach -nobrowse -readonly -mountpoint "$RUNNER_TEMP/image" packages/*.dmg >/dev/null
cp -R "$RUNNER_TEMP/image/Sidestone.app" /Applications/
app=/Applications/Sidestone.app
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$app"
echo "== Gatekeeper"; spctl --assess --type execute -vv "$app"; xcrun stapler validate "$app"
# A person presses Open in the first dialog. Nobody is here to do that, so the mark goes away.
xattr -dr com.apple.quarantine "$app"
open "$app"; sleep 12; shot 1-first-start
osascript -e 'tell application id "io.github.uncrayon.sidestone" to quit'; sleep 4
data="$HOME/Library/Application Support/io.github.uncrayon.sidestone"; ls -R "$data" | head -30
mkdir -p "$data/engine/networks"; cp "$NETS"/kata1-b18* "$NETS"/b18* "$data/engine/networks/"
open "$app"; sleep 10; shot 2-with-networks
ax press "Skip all"; sleep 2; shot 3-home
ax press "New game"; sleep 2; ax press "Another person here"; sleep 1; ax press "9×9"; sleep 1; shot 4-new-game
ax press "Start game"; sleep 3
at() { ax board "$1" "$2" "$3"; sleep "${4:-2}"; }
B=${BOARD:-Board}
at "$B" .5 .5; at "$B" .298 .5; at "$B" .0955 .904; at "$B" .904 .0955 25; shot 5-two-blunders
ax press "Territory"; sleep 2; ax press "Hint"; sleep 4; shot 6-territory-and-hint
ax press "Resign"; sleep 2; shot 7-resign
ax press "Review"; sleep 3; shot 8-after
ps -Ao pid,pcpu,rss,etime,comm | grep -i sidestone
ls ~/Library/Logs/DiagnosticReports 2>/dev/null | grep -i sidestone && exit 1
pgrep -x sidestone >/dev/null || { echo "The app is gone"; exit 1; }
