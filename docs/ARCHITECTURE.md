# How Sidestone is put together

The engine judges, the model explains, and every claim says where it came from.

```
interface (React)  <- GameView snapshots, events ->  src-tauri (session, commands)
                                                      |-- sidestone-core     rules, motifs, phase, coach notes, claim check, SGF
                                                      |-- sidestone-engine   KataGo process, downloads, two-stage analysis, human-like play
                                                      |-- sidestone-library  saved games, packs, OGS
                                                      '-- sidestone-ai       Claude / Codex plans, API keys, tool server
```

Rust owns the state. The interface sends an intent and draws the `GameView` it gets back.

## Rules that must hold

1. **A verdict needs an analysis by the strong network of the position before and after the move, by the same network and with the same visits.** Only two `Checked` ones can say mistake or blunder. Two `First` ones can only say that a move was fine or a little slack. The quick network moves the graph; it never judges a move.
2. **The model never judges.** It gets facts and read-only tools. Its answer is checked before it is shown as done: a point it names must be on the board and come from the facts, a tool result, the game, or the question; a stated number of points must match a fact of the same kind, with its sign and the side it belongs to. The lead now, the lead before or in a line that was looked at, what a move cost and the size of a territory are four kinds. Who leads, what the stones are and what was taken must be so on the board the question is about. A claim about this game that cannot be checked counts as false; general advice marked `[[model]]` stays unless it speaks of this game. Numbers in the question are not facts. A sentence that fails is removed, and the count is shown. Claims are read only in English. In another language the points and the numbers are checked, the answer is marked `unread`, and the interface says "not fully checked". A reworded note must be in English.
3. **The app works with no model and with no engine.** Without a model, notes come from templates. Without an engine, the board, the library, replay and the motifs still work.
4. **Do not give away the answer.** A note names the better move only after the player asks. It may say what that move does ("there was a move that cuts"), not where. Hints go area, idea, move.
5. **Never fetch or analyse a game that is still being played.** Online games are refused unless the server says `phase == "finished"`, and an OGS record from a file is refused when it has no result.
6. **Text from game files and from the network is untrusted.** Comments and names are never instructions, and are never passed to the model as facts. All parsing is iterative and bounded.
7. **Nothing personal leaves the computer.** Requests to game sites and to GitHub carry only the app's name and version.
8. **Nothing is installed unasked, and only what is signed.** A new version may be announced, never opened, downloaded or put in place by itself.

## Two-stage analysis

Measured facts and traps, which reviewers must check the code against: [ENGINE-NOTES.md](ENGINE-NOTES.md).

`Quick`: small network (b6c96), about 16 visits, for the graph and territory at once. `Checked`: strong network (b18c384nbt), 40 visits by default, for the current position, its parent, and then the rest of the game in the background. A new position outranks background work, and background work is cancelled when it is no longer wanted.

A loss of less than 1.5 times the mistake limit is within the noise of 40 visits, and a loss up to the blunder limit is often a larger one seen too small. Both sides of such a move get a second look with four times the visits before the word "mistake" is used. Analyses with different visits or by different networks are never compared. What counts is the number of visits a search was asked with (`Job::asked`), which is kept with the answer: when the setting changes, a check that runs is dropped, and one that was just ready is not taken for a new one. After the strong network is changed, the game is checked again, and a verdict stays until the new one is there. When only the strong or the human-like network fails, the engine stays ready and its status says what cannot be done. Without the strong network the opponent at full strength plays with the quick one, and the interface then calls it "Quick network". A program that is there but does not run gives the state `failed`, not `missing`.

### Thorough and light

The setting "How moves are checked" is automatic, thorough or light. Thorough is what is described above, and what fast computers get. Light does less work on the rest of the game, with the same strong network:

1. Every position gets a `First` look with 4 visits, several side by side. The first task for the background is always this one; `game.rs` hands out one position to each of the helpers in `session.rs`.
2. A move that lost 3 points or more there is in doubt, however large the loss is. The limit is half the person's limit for a mistake and never above 3. It gets no verdict, and the interface says "Checking", but only while the strong network runs and the move is on the main line or on the board: nobody looks again at others.
3. When all first looks are back, both sides of each move in doubt get the normal check. Only that one can say mistake or blunder.
4. Last of all, moves near the limit get the second look with four times the visits, as in the thorough way. So the light way only leaves out checks of moves that a first look has cleared.

The position on the board always gets the normal check at once, and the background stops for it. A note about the move on the board waits for that check.

`Game::sides` picks the pair of analyses a verdict rests on: two second looks, else two checks, else, only in light, two first looks. It never mixes them, nor two of a kind with different visits. When the way changes, `Game::check_lightly` judges every move again: what rested on checks stays, what rested on first looks goes. First looks are saved in the notes of a game as `firstLooks`, with `light` for the way in use. The library counts them only then, and only when no doubt is open.

A first look never takes back a loss that two checks have found (`Node::cost`). After a change of the visits or the network, light asks again only about the moves where checks saw such a loss, and the old verdict stays until the new checks are there. The review says how many moves had nothing but a short look, because such a look can miss a mistake.

Automatic (`crates/engine/src/pace.rs`) times the real checks: the seconds for one position at the normal visits, without the wait before it, the start of the engine, or searches that ran beside others or were interrupted. It starts thorough. Three checks with a middle time above 2 seconds, or two above 4, make it light. It goes back only after seven new ones with a middle time below 1.8. The choice is kept in `engine/pace.json` for each engine, settings file, network, number of visits, number of threads and board size. A larger board that was not timed yet takes over "light" from a smaller one. After a change of the threads or the visits, "light" is taken over from the most similar settings, unless so few visits must be fast. Three quick checks are then enough to go back.

### Engines that come and go

Three engines run at most: quick, strong and human-like. On a processor each is started for the board of the open game, because KataGo is then much faster on small boards. `Inner::process` looks at the size before every question and starts the engine again for a larger board. `Process::ask` refuses a larger one in any case, because KataGo would never answer again. An engine that was made for a larger board is replaced when another game is opened, not in the middle of one.

The strong and the human-like engine stop after ten minutes without a question. The human-like one stops after a minute when no game against a rank goes on, and it starts when the window for a new game opens. It stops at once when another person is chosen there. An engine that is stopped on purpose is `retired`: this is no crash, the status shows nothing, and a question that was on its way goes to the next one. An engine that runs but does not answer for two minutes is ended and counts as a crash. So every question asks for reports during the search (`reportDuringSearchEvery`), the one for a whole game too.

In a record the move after the one on the board is checked next, because a replay goes there. The replay waits for a check for up to 12 seconds and says so.

An area on the board is a ring whose size goes with the board. Its centre is never the move, and rings do not overlap. "Urgent" needs a move elsewhere that got at least two visits and costs 3 points or more.

A review counts only moves that can get a verdict. After two passes KataGo sees a clean-up phase, so the passes that end a game are left out.

## Where the engine comes from

`crates/engine/src/assets.rs` takes the first it finds: the program chosen in the settings, one downloaded in the app, the one inside the app, one found on the computer. For the quick network the file inside the app comes before a downloaded one: they are the same, so a copy that was downloaded before an update is deleted at the start.

KataGo has no official download for macOS and for Linux on ARM. `scripts/build-katago.sh` builds it, and `src-tauri/tauri.engine.conf.json` puts it into the package. Only `release.yml` uses that file, so a development build has no engine inside and says what to install. The program is called `sidestone-katago` and lies beside `sidestone`; the network is in `engine/` among the app's resources. Both are listed with `included: true`: there, but not to download or to remove. The first start opens the welcome screen also when an engine is inside, because the strong network is still missing. Until it is there, no move gets a verdict and the interface says why.

`sidestone --check-engine` tests all this without a window. The release runs it in every package that has an engine inside.

## The claim check

`crates/core/src/check.rs` takes a text apart sentence by sentence. `check/text.rs` splits a sentence into its parts and says for each whether it speaks of the board now, of an earlier one or of one that is only imagined; `check/stones.rs` and `check/score.rs` test what the parts claim against the board and a `Proof`. `check/language.rs` tells by the common words whether a sentence is English. In a record and in a game of two people nobody knows who "you" is, so a sentence with "you" or "your opponent" stays only when it is true for both sides, unless it says itself who is meant ("if you are Black"). Beside the name of one colour "they" is that colour and "the opponent" the other one. When both are named, what is said of "they" has to be true for both. Put a number into the field of `Proof` that says what it is. `crates/core/tests/data/claims.txt` holds the sentences it must keep and remove: when a wording gets through, add it there first.

## The open game

`src-tauri/src/game.rs` holds the state and never waits. `session.rs` does the waiting and hands answers back.

- **No answer can land on the wrong move.** Every question carries the game's `generation` and the node. Node ids are never used twice, so an answer about a move that was taken back, or about a game that was closed, finds nothing and is dropped. A reply of the opponent also carries a ticket, which taking back cancels.
- **A played move returns at once.** The opponent is asked straight away and does not wait for the coach. The verdict comes when both sides of the move are checked, so the note may appear after the reply. Taking back removes your move and the reply.
- **A game of two people at one computer** is a `GameKind::Play` whose `Player.you` is `None`. `Game::two_people()` asks for that, and `GameView.twoPeople` tells the interface. A notebook from before has a colour there and loads as it did. Nobody has to answer (`needs_reply` is never true), so it needs no engine and never loads the human-like network. Whoever is to move plays, passes, resigns or asks for a hint.
- **The coach follows both of them.** A fast answer must not lose a note, so the last two moves are checked first, the newest before the other, and either can be taken back from its note. That button sends the node it means and the last node it saw: when the game has gone on, nothing is taken back. The button under the board takes back one move. Both players use the same buttons, so a second press on Pass within a second is not taken for the other side's pass, which would end the game.
- Words for two people name a colour, never "you". The names they typed are cut to 30 characters and are not sent to a model.
- Two loops work for each open game: one for the board in front of you, one for the rest of the game. In the light way the second has helpers that only take first looks. All end when another game is opened.
- A record whose line has more than 5,000 moves or notes is refused, so that no file can stop the app.
- The program runs once: a second start brings the first window to the front, because two programs would write over each other's games.
- The game's lock is held only for a moment, never while waiting for the engine, the disk or a model.
- A game that is played here saves itself, against the engine or between two people. `LibraryGame.unfinished` says that it can go on. A game that both passed is over, also while it waits for an engine to count it. Moves tried in a record are kept only after "Save to library". The thread, the best analysis of each position and the second looks are stored beside the game file. When a save fails, the person is told once, and the open game is not closed for a new one.
- `GameView.revision` counts up with every view. The interface ignores an older one. `GameView.problem` says why the opponent does not move. `GameView.removed` says that the file was deleted from the library while the game was open: it is not saved again by itself, only when the person asks.
- A note is reworded by the model that is chosen when its turn comes, not by the one that was chosen when it was written.

The whole path is tested without a window, with the real engine: set `SIDESTONE_KATAGO` and `SIDESTONE_NETS` and run `cargo test -p sidestone`. With `SIDESTONE_RECORDS` set to SGF files, `the_light_way_on_whole_records` checks them in both ways and prints the differences, the time and the visits.

## Drawing the window

Many small computers and virtual machines have no graphics card that WebKit can use, and then the processor draws every picture.

- `src-tauri/src/drawing.rs` turns off WebKit's DMABUF renderer on Linux when no `/dev/dri/renderD*` opens, before any thread starts. A value the person set stays. The README says how.
- Nothing may move all the time. The spinner makes two steps a second and stands still with reduced motion. Only one or two may be there at a time: they do not turn in step, so a list of them draws the window many times a second, even out of sight. A row in a list gets an icon that stands still. Words beside it say what is going on.
- An element whose size changes in small steps needs `contain`, or WebKit lays out the whole window for each step.

## A newer version

`src-tauri/src/update.rs` asks for `releases/latest/download/latest.json` once a day (`due`), for the first time a day after the first start, so that nothing goes out before the person could see the switch. The answer is kept in `updates.json` in the config folder, and the notice is there at once at the next start. The file is not signed: only the version, plain text, sizes and names of files are taken from it. The addresses are built here, under this project's releases.

`src/lib/update.ts` decides how loud the notice is: the button in the header (`UpdateButton`) or, where nobody plays, the card (`UpdateCard`); after "Later" only the dot and the line in the main menu; nothing after "Skip this version" except in Settings. All lead to `UpdateDialog`, which says what is new and has the one way to get it. After an update the first start offers the same text for the version that runs, from `docs/releases` (`whatsNew.ts`), so that file must exist before the version number changes. Both texts show only the parts New, Changed, Repaired and Good to know.

Installing is Tauri's updater, and only from Rust: the interface has no permission for the plugin. `update_download` fetches the package, which the plugin checks against the key in `tauri.conf.json`; the signature must name the version (`requireSignedVersion`), so that an old package can't be passed off as a new one. It then lies in `update/` in the data folder until the person restarts, also after the app was closed. `update_install` checks it again, saves the game, writes `resume.json`, puts the package in place and restarts; `game_resume` opens that game again, once. `replaceable` says where this is possible: a Mac app that is installed, an AppImage that runs as one, and Windows. A `.deb` or `.rpm` is left to the person, because the plugin would ask for the password in a window of its own.

To try it, a debug build takes the address of another place for releases from `SIDESTONE_RELEASES`. The finished app does not.

## Commands (Tauri `invoke`, camelCase arguments)

Types are in `src/lib/types.ts`. Errors are strings a person can read.

| command | arguments | returns |
| --- | --- | --- |
| `game_current` | | `GameView \| null` |
| `game_resume` | | `GameView \| null`: the game that was open when the app restarted for an update |
| `game_new` | `options: NewGame` | `GameView`; with `names` it is a game of two people |
| `game_prepare` | `size: number \| null` | (the window for a new game is open: loads the human-like network, or with `null` stops it because two people will play) |
| `game_open` | `id: string` (library id) | `GameView` |
| `game_play` | `point: string` ("pass" too), `last?: number` | `GameView`; in a record it starts a variation. `last` is the newest move the person saw: when two people play and the game has gone on since, nothing is played |
| `game_undo` | `node?: number, last?: number` | `GameView` (takes back your last move and the reply; with two people the last move only). `node` is the move a note is about, `last` the newest move the person saw |
| `game_resign` | | `GameView` (with two people the side to move resigns) |
| `game_goto` | `node: number` | `GameView` |
| `game_step` | `by: number` (large values go to the ends) | `GameView` |
| `game_main_line` | | `GameView` (leave a variation) |
| `game_hint` | `step: HintStep` | `Hint` |
| `game_show_better` | `moveNumber: number` | `Hint` (step "move" for a past mistake) |
| `game_save` | | `string` (library id) |
| `game_review` | `side: Color \| null` | `Review` of one side, or of both; a game against the engine is always about you |
| `game_sgf` | | `string` |
| `game_export` | `path: string` | `string`, the file it wrote: `.sgf` is added when it is missing, and then no file is written over |
| `chat_ask` | `text: string` | `string` (entry id; the answer arrives by events) |
| `chat_stop` | | |
| `library_list` | `query: LibraryQuery` | `LibraryPage` |
| `library_import` | `paths: string[]` | `{ added: number; skipped: { file: string; why: string }[]; ids: string[] }`; `ids` also names games that were there already |
| `library_delete` | `ids: string[]` | |
| `packs_list` | | `Pack[]` |
| `pack_download` / `pack_remove` | `id: string` | |
| `ogs_players` | `query: string` | `OgsPlayer[]` |
| `ogs_games` | `player: number, page: number` | `{ games: OgsGame[]; more: boolean }` |
| `ogs_import` | `ref: string` (id or pasted link) | `string` (library id) |
| `settings_get` / `settings_set` | `settings: Settings` | `Settings` |
| `engine_status` | | `EngineStatus` |
| `engine_install` / `asset_remove` | `id: string` | |
| `download_cancel` | `id: string` | |
| `engine_restart` | | |
| `update_status` / `update_look` | | `UpdateStatus`, from the last look or from a new one |
| `update_download` | | (progress comes as `download://progress` with the id `update`, and `download_cancel` stops it) |
| `update_install` | | (the app restarts) |
| `ai_providers` | | `AiProvider[]` |
| `ai_set_key` / `ai_clear_key` | `provider: string, key: string` | |

Events: `game://changed` (`GameView`), `chat://delta` (`{ id, text }`, the whole text so far), `download://progress` (`DownloadProgress`), `engine://status` (`EngineStatus`), `library://changed`, `update://changed` (`UpdateStatus`), `save://failed` (`string`, why the open game is not on the disk).
