#!/usr/bin/env bash
# Has a KataGo analyse one position with nothing around it: no PATH beyond the system, no settings of its own.
#   scripts/check-engine.sh <program> <network>
set -euo pipefail
program=${1:?name the program} network=${2:?name the network}
home=$(mktemp -d)
trap 'rm -rf "${home:?}"' EXIT
alone=(env -i PATH=/usr/bin:/bin "HOME=$home")

"${alone[@]}" "$program" version
cat >"$home/analysis.cfg" <<END
reportAnalysisWinratesAs = BLACK
logToStderr = true
numAnalysisThreads = 1
numSearchThreadsPerAnalysisThread = 2
nnMaxBatchSize = 4
maxVisits = 16
homeDataDir = "$home"
END
# Black has five stones on a small board and White has none, so Black must be far ahead.
query='{"id":"check","boardXSize":9,"boardYSize":9,"rules":"japanese","komi":6.5,"initialPlayer":"W","includeOwnership":true,"moves":[],"initialStones":[["B","C3"],["B","C7"],["B","G3"],["B","G7"],["B","E5"]]}'
if ! printf '%s\n' "$query" | "${alone[@]}" "$program" analysis -config "$home/analysis.cfg" -model "$network" >"$home/answer.json" 2>"$home/log.txt"; then
  tail -n 40 "$home/log.txt" >&2
  echo "check-engine: the engine stopped" >&2
  exit 1
fi
score=$(sed -n 's/.*"rootInfo":{[^}]*"scoreLead":\(-\{0,1\}[0-9.]*\).*/\1/p' "$home/answer.json")
if ! grep '"ownership":\[' "$home/answer.json" >/dev/null || ! awk -v s="${score:-0}" 'BEGIN { exit !(s > 30) }'; then
  cat "$home/answer.json" >&2; tail -n 40 "$home/log.txt" >&2
  echo "check-engine: that is not the answer to this position" >&2
  exit 1
fi
echo "It analysed a position: Black leads by $score."
