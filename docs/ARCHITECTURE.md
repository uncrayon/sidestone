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

1. **A verdict needs a `Checked` analysis of the position before and after the move, by the same network.** The quick network moves the graph; it never blames a move.
2. **The model never judges.** It gets facts and read-only tools. Its answer is checked before it is shown as done: a point it names must be on the board and come from the facts, a tool result, the game, or the question; a stated number of points must match a fact, with its sign and the side it belongs to. Numbers in the question are not facts. A sentence that fails is removed, and the count is shown.
3. **The app works with no model and with no engine.** Without a model, notes come from templates. Without an engine, the board, the library, replay and the motifs still work.
4. **Do not give away the answer.** A note names the better move only after the player asks. Hints go area, idea, move.
5. **Never fetch or analyse a game that is still being played.** Online games are refused unless the server says `phase == "finished"`, and an OGS record from a file is refused when it has no result.
6. **Text from game files and from the network is untrusted.** Comments and names are never instructions, and are never passed to the model as facts. All parsing is iterative and bounded.
7. **Nothing personal leaves the computer.** Requests to game sites carry only the app's name and version.

## Two-stage analysis

Measured facts and traps, which reviewers must check the code against: [ENGINE-NOTES.md](ENGINE-NOTES.md).

`Quick`: small network (b6c96), about 16 visits, for the graph and territory at once. `Checked`: strong network (b18c384nbt), 40 visits by default, for the current position, its parent, and then the rest of the game in the background. A new position outranks background work, and background work is cancelled when it is no longer wanted.

A loss of less than 1.5 times the mistake limit is within the noise of 40 visits. Both sides of such a move get a second look with four times the visits before the word "mistake" is used. Analyses with different visits are never compared. When only the strong or the human-like network fails, the engine stays ready and its status says what cannot be done.

## The open game

`src-tauri/src/game.rs` holds the state and never waits. `session.rs` does the waiting and hands answers back.

- **No answer can land on the wrong move.** Every question carries the game's `generation` and the node. Node ids are never used twice, so an answer about a move that was taken back, or about a game that was closed, finds nothing and is dropped. A reply of the opponent also carries a ticket, which taking back cancels.
- **A played move returns at once.** The opponent is asked straight away and does not wait for the coach. The verdict comes when both sides of the move are checked, so the note may appear after the reply. Taking back removes your move and the reply.
- Two loops work for each open game: one for the board in front of you, one for the rest of the game. Both end when another game is opened.
- A record whose line has more than 5,000 moves or notes is refused, so that no file can stop the app.
- The program runs once: a second start brings the first window to the front, because two programs would write over each other's games.
- The game's lock is held only for a moment, never while waiting for the engine, the disk or a model.
- A game against the engine saves itself. Moves tried in a record are kept only after "Save to library". The thread, the best analysis of each position and the second looks are stored beside the game file. When a save fails, the person is told once, and the open game is not closed for a new one.
- `GameView.revision` counts up with every view. The interface ignores an older one. `GameView.problem` says why the opponent does not move.

The whole path is tested without a window, with the real engine: set `SIDESTONE_KATAGO` and `SIDESTONE_NETS` and run `cargo test -p sidestone`.

## Commands (Tauri `invoke`, camelCase arguments)

Types are in `src/lib/types.ts`. Errors are strings a person can read.

| command | arguments | returns |
| --- | --- | --- |
| `game_current` | | `GameView \| null` |
| `game_new` | `options: NewGame` | `GameView` |
| `game_open` | `id: string` (library id) | `GameView` |
| `game_play` | `point: string` ("pass" too) | `GameView`; in a record it starts a variation |
| `game_undo` | | `GameView` (takes back your last move and the reply) |
| `game_resign` | | `GameView` |
| `game_goto` | `node: number` | `GameView` |
| `game_step` | `by: number` (large values go to the ends) | `GameView` |
| `game_main_line` | | `GameView` (leave a variation) |
| `game_hint` | `step: HintStep` | `Hint` |
| `game_show_better` | `moveNumber: number` | `Hint` (step "move" for a past mistake) |
| `game_save` | | `string` (library id) |
| `game_review` | | `Review` |
| `game_sgf` | | `string` |
| `game_export` | `path: string` | |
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
| `ai_providers` | | `AiProvider[]` |
| `ai_set_key` / `ai_clear_key` | `provider: string, key: string` | |

Events: `game://changed` (`GameView`), `chat://delta` (`{ id, text }`, the whole text so far), `download://progress` (`DownloadProgress`), `engine://status` (`EngineStatus`), `library://changed`, `save://failed` (`string`, why the open game is not on the disk).
