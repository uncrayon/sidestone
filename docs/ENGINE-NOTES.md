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

## For slow computers

Measured with the processor version on one x86 computer with four cores, except the last point. Nothing here was measured on a Raspberry Pi or a small MacBook.

- **One search gets one thread for each 8 visits.** A search of 4 visits uses one core, whatever the settings say. So first looks go side by side: 8 of them took 2.5 s one by one and 1.0 s together.
- **First looks find what to check, not what to say.** 411 moves of public games, of which 71 were mistakes by a far longer search: 40 visits for all missed 6 and called 3 moves a mistake that were none. 4 visits first, and 40 from a loss of 3 points on, gave the same 6 and 3. From 4 points on it missed one more. None of the missed ones was a blunder, but on other games one was: see below. A move that is the first look's own best choice can still be in doubt: asking about it costs one move in 200.
- **What the second look with 160 visits is worth.** In seven whole games of weak players (1127 moves), 63 moves lost 6 to 12 points at 40 visits. A larger network was the judge. Without the second look, 9 moves were called mistakes that were none, with it 3; 9 mistakes and blunders were taken for each other, with it 2. It also takes back some real ones: 28 were missed instead of 21. It costs up to 320 visits for each such move, as much as eight checks. The light way keeps it, because a wrong accusation is the worst error, but does it last. Stopping it at 9 points would save a quarter of it and leave 4 wrong mistakes and 5 wrong grades.
- **Whole games in the app, both ways.** Mistakes and blunders found, time and visits, without the start of the engine:

  | public game | thorough | light |
  | --- | --- | --- |
  | 19x19, 187 moves | 10, 308 s, 10,930 visits | 11, 180 s, 6,769 visits |
  | 13x13, 87 moves | 2, 65 s, 3,935 visits | 2, 31 s, 1,988 visits |
  | 13x13, 111 moves | 0, 77 s, 4,619 visits | 0, 19 s, 986 visits |
  | 9x9, 53 moves, four times | 1, 2, 3 and 3, 26 s, 2,508 to 2,994 visits | 3 each time, 14 s, 1,521 visits |

  In these games light found every mistake that thorough found, and called up to two more. Most of these lie at the limit, such as 6.2 points against 6.0. In one run of the 9x9 game thorough saw 2.2 and 2.7 points where light, and thorough in the other runs, saw 6 to 7: a search is not the same twice. The more mistakes a game has, the less light saves.
- **A first look can miss a blunder.** Ten other public games (four 9x9, three 13x13, three 19x19, 1146 moves), both ways in the app: 228 mistakes and blunders were found by both, 1 only by light and 9 only by thorough. Seven of the 9 cost 6 to 7 points. The worst was move 24 of a 9x9 game: thorough saw 15.4 points, a larger network 15.9, and the first looks 2.4, so light called it good. Asked again, first looks saw 2.6 to 4.7. So the review says how many moves had a short look only.
- **A question about a board larger than `maxBoardXSizeForNNBuffer` stops KataGo for good.** The log says "Async bot thread failed", the program lives on, `query_version` still answers, and no question gets an answer any more, not even one about a small board. Smaller boards than the buffer are fine. With the buffer at the size of the board, the strong network is 2.5 times faster on 9x9 and 1.5 times on 13x13. This is only set on the processor versions, and never over the person's own settings file.
- **The opponent needs few visits.** 16 against 60 at 368 positions from 33 games, from two fifths of a full board on: every pass and every lost game that 60 visits saw, 16 saw too. 16 saw three more, and those are asked again with 60, as is every position after that and what a pass costs. It halves the processor's work (0.47 s against 1.04 s); the time to answer is about the same with four cores, because the human-like network is most of it. With 1 visit there are no candidates at all, which reads as a pass.
- **The cache for positions.** A record of 260 moves was asked again at 40 visits after the first pass. With 2^17 or 2^15 entries this cost 0.22 ms a visit, with 2^14 0.34, with 2^13 1.4, and 2.3 without any. So 2^15 for the strong engine and 2^14 for the others. The memory it saves only shows in long sessions: after 58,000 visits it was 109 MB with 2^14 and 122 MB with 2^17.
- **Metal keeps its settings.** Our own Metal engine was timed on GitHub's macOS 15 and macOS 26 computers, three times for each setting. Both are virtual ("Apple M1 (Virtual)"), so a real Mac may rank the settings in another way, and will have other times. Time for one 19x19 position, macOS 15 and macOS 26:

  | what the app asks | settings now | others |
  | --- | --- | --- |
  | 40 visits, one position | 4 threads: 0.76 and 0.66 s | 1 thread: 0.88 and 0.71 s, 2: 0.95 and 0.72 s, 3: 0.82 and 0.67 s, 5: 0.73 and 0.58 s |
  | 160 visits, one position | 4 threads: 2.87 and 2.31 s | 1 thread: 3.68 and 2.81 s, 8: 2.43 and 2.03 s |
  | 4 visits, seven side by side | 4 searches: 0.094 and 0.083 s | 8 searches: 0.070 and 0.059 s, but one run in three was slower than now on macOS 15 |
  | opponent, 60 visits | 4 threads: 0.31 and 0.27 s | 1 thread: 0.28 and 0.25 s |
  | opponent, 16 visits | 4 threads: 0.21 and 0.18 s | 1 thread: 0.13 and 0.10 s |

  An older test found one thread faster in long searches. At the visits of the app it is slower. More than four win a little time, but as a rule more threads make a short search weaker. That was not measured here, so four stay. The opponent asks for 60 visits on Metal, where one thread wins no more than the runs differ among themselves. One thread is clearly better only with 16 visits, which only the processor versions use: try it again if that changes.
