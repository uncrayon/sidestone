# What we measured about the engine

Each point was tested with KataGo 1.19.0 before or during the build. Code that breaks one is a bug.

- **Send `initialPlayer` always.** With no moves, KataGo assumes Black, or White when handicap stones are set. Leaving it out made the first move of one game look 10.8 points wrong.
- **Keep three kinds of query apart.** Position analysis keeps `ignorePreRootHistory=true` (the default). Only the human-like policy query uses `false`; using it for analysis doubled the error in points lost.
- **Loss is the score before minus the score after**, both from the same network, rules, komi and visits. The played move is often missing from the parent's candidates. `focusMoves` (works in 1.19.0, ignored without a word in 1.16.4) gives it an entry.
- **Noise.** Two runs at 100 visits differ by about 0.3 points (median) and 1.1 (one in ten). Under about 1.5 points, call a move fine. A lost win rate in a decided game says little: judge by points.
- **Human profiles run from `rank_20k` to `rank_9d`.** `rank_25k` is an error. Clamp.
- **Endgame.** The cost of a pass alone is too spiky to find it, above all on 9x9 and 13x13. Settled area is the main signal. A neutral point is worth about a point under Chinese rules and nothing under Japanese.
- **File names matter.** KataGo tells `.txt.gz` from `.bin.gz` by the name. Keep the original name, and do not test a file under a `.part` name.
- **Linux builds are AppImages.** Unpack once with `--appimage-extract` at install and start the program inside. If the launcher is used with `APPIMAGE_EXTRACT_AND_RUN=1`, killing it leaves KataGo running.
- **Stopping.** Close stdin, wait, then kill the whole process group.
- **After an install, run `katago version`** and show a clear message if it fails. Linux needs glibc 2.34 and OpenSSL 3. There is no official build for macOS or ARM, so we build these ourselves (`scripts/build-katago.sh`).
- **Claim check.** Phrases that a plain number check missed: "nine points", "a 9-point loss", "Points lost: 9", "White is ahead by 20", "This group will die". "3-3 point" and "4-4 point" are normal terms and must survive.
- **Ownership swings with the turn.** Far from the last move, a group in doubt goes up after each move of its owner and down after each of the other side: 0.36, -0.01, 0.47, -0.07 for the same stones. Blame or credit a move only for groups near it, or near the better move.
- **A calm map can hold a large move.** In one game the best move was worth 7 points for 30 moves while the map around it looked decided. Ask what the other candidates lose, for the hint and before calling it the endgame.
- **Our own builds.** Apple silicon gets the Metal version, Intel Macs the processor version with AVX2 (every Intel Mac with macOS 13 has it), ARM Linux the plain processor version. The Intel app also opens on Apple silicon, through Rosetta, which has AVX2 only since macOS 15. Without it the engine inside is left out, so that one from Homebrew can run, and the message says which app to get. Homebrew's libraries must stay out: the build stops when the program needs anything that is not part of the system. The linker leaves Xcode's folders in the Metal version as places to look for libraries, so they are removed before signing. KataGo needs libzip only to write training data.
- **Licences.** KataGo's and its networks' MIT-style notices belong in the app's third-party notices. What our own builds are made of is in `src-tauri/licences/engine.txt`, copied from the sources by the build script. Eigen is under MPL-2.0: say where its source is.
