#!/bin/bash
set -euo pipefail
mkdir -p "$NETS"; cd "$NETS"
k=https://media.katagotraining.org/uploaded/networks/models/kata1
get() { curl -fsSL --retry 4 -o "$2" "$1/$2"; echo "$3  $2" | shasum -a 256 -c -; }
get $k kata1-b6c96-s175395328-d26788732.txt.gz 48d6754de3c4754f95bf6a5ca40957a49e5e915aaaeede133a17b9ccf8fa5fcb
get $k kata1-b18c384nbt-s9996604416-d4316597426.bin.gz 9d7a6afed8ff5b74894727e156f04f0cd36060a24824892008fbb6e0cba51f1d
get https://github.com/lightvector/KataGo/releases/download/v1.15.0 b18c384nbt-humanv0.bin.gz 637746e44f0efe00ad1245a50aa9bbf0716efe364c43965ead97bd6835d84ab5
