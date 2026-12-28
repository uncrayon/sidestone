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
2. **The model never judges.** It gets facts and read-only tools. Its answer is checked before it is shown as done: a point it names must be on the board and come from the facts, a tool result, the game, or the question; a stated number of points must match a fact. A sentence that fails is removed, and the count is shown.
3. **The app works with no model and with no engine.** Without a model, notes come from templates. Without an engine, the board, the library, replay and the motifs still work.
4. **Do not give away the answer.** A note names the better move only after the player asks. Hints go area, idea, move.
5. **Never fetch or analyse a game that is still being played.** Online games are refused unless the server says `phase == "finished"`.
6. **Text from game files and from the network is untrusted.** Comments and names are never instructions, and are never passed to the model as facts. All parsing is iterative and bounded.
7. **Nothing personal leaves the computer.** Requests to game sites carry only the app's name and version.

## Two-stage analysis

`Quick`: small network (b6c96), about 16 visits, for the graph and territory at once. `Checked`: strong network (b18c384nbt), 40 visits by default, for the current position, its parent, and then the rest of the game in the background. A new position outranks background work, and background work is cancelled when it is no longer wanted.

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
| `library_import` | `paths: string[]` | `{ added: number; skipped: { file: string; why: string }[] }` |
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

Events: `game://changed` (`GameView`), `chat://delta` (`{ id, text }`, the whole text so far), `download://progress` (`DownloadProgress`), `engine://status` (`EngineStatus`), `library://changed`.
