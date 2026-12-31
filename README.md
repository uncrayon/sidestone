# Sidestone

Play, replay and review Go with a coach beside the board.

[KataGo](https://github.com/lightvector/KataGo), a strong Go engine, judges the moves on your own computer. The coach
says in plain words what happened. If you like, a language model answers your questions about the game. You can also use
the app without one.

It is made for people who play a little, or who are coming back to the game. The name is a placeholder and may change.

![A game against the engine. The coach points out a mistake and answers a question about it.](docs/images/coach.png)

*The pictures show the interface with example data, not a real game with the coach.*

## What it does today

- **Play** on 9×9, 13×13 or 19×19 against an opponent that plays like people of a rank you choose, from 20 kyu to 9 dan,
  or against the engine at full strength. With handicap, and with Japanese or Chinese rules.
- **Play with another person** at the same computer. You take turns, and the coach speaks about the moves of both sides.
  The hints, the territory, the questions and the review work as in any other game. In the review you choose one side or
  both. You can start such a game before the engine is installed.
- **Hear about mistakes.** When a move costs too much, the coach tells you what went wrong. You can take the move back,
  ask for the better move, or play on. You choose how much the coach says and what counts as a mistake.
- **Get hints in three steps:** where to look, then the idea, then the move.
- **See the position:** who is ahead, whose territory is where, areas worth a look, groups in danger, and whether the
  game is in the opening, the middle game or the endgame.
- **Replay a game** at your own pace. The replay can stop at mistakes and large captures. Try your own moves at any point.
- **Review a game:** where it turned, which part cost the most points, and which moves to look at again.
- **Ask questions** about the position in front of you, if you have chosen a model.
- **Keep a library.** Import SGF files, download collections of professional games, or fetch finished public games from
  [Online Go Server](https://online-go.com) (OGS).

![The first of three hints: the coach names an area, not the move.](docs/images/hint.png)

## What it does not do yet

- **Not signed for Windows.** Windows warns you before it opens the installer. The Mac app is signed and notarized.
- **Hardly tested on Windows and macOS.** The automated tests pass there, but so far it has only been used on Linux.
- **No play over the internet.** Two people share one computer. The app does not connect you with players elsewhere.
- **No updates by itself for `.deb` and `.rpm`.** The app tells you about a newer version and has the right file for you,
  but you install it. The Mac app, the Windows app and the AppImage can do it themselves, when you say so.
- **No live mode.** Following a game while it is played is only an idea. The app refuses games that are still being
  played on OGS, because help from an engine during a game is cheating.
- **The interface is in English only.** You can ask the model in another language, but then its answer is checked less:
  see below.
- **Without a graphics card it is slow.** One checked move takes a few seconds, and a whole game many minutes. When a check
  takes more than about two seconds, Sidestone checks the rest of a game in a lighter way. You can choose this yourself
  in the settings.

## How the coach stays honest

Language models are often wrong about Go, and they sound sure of themselves. So each part has one job.

1. **The engine judges.** A move is only called a mistake after the strong network has looked at the position before and
   after it. When the result is close to the limit, both positions get a longer second look first. On a slow
   computer the rest of the game gets a short look by the same network first. Every move that seems to lose much is then
   checked in full before the app calls it a mistake. A short look can miss one, so the review says how many moves had
   nothing more.
2. **Rules explain.** Captures, atari, cuts and ladders are read from the board by ordinary code. The coach's own notes
   are built from these facts and from the engine's numbers. No model is needed.
3. **The model only puts facts into words.** It gets the facts and can look things up in the open game, but it is told
   never to judge a move itself.
4. **Its words are checked.** A sentence is taken out when it names a point that nobody gave it, states a score, a chance
   or a loss that no fact supports, names the wrong side as the leader, or says something false about the stones on the
   board. The app shows how many sentences were taken out. General advice is marked as such. Sidestone reads claims only
   in English. In another language it checks the points and the numbers, and the answer says "not fully checked".

**The check is not perfect.** It finds wrong points and numbers better than wrong reasoning. A sentence with a false idea
and no number in it can get through, and a correct one can be removed. The engine makes mistakes too, above all with
little time to think. In a small trial in December 2026 with new sentences about one position, the check kept all 22 true
ones and took out 21 of 30 false ones, so about a third got through. When something looks odd, try the moves on the board.

## What is downloaded

Apart from a small file that says which version is the newest ([below](#updates)), the app downloads nothing until you ask for it. At the first start it offers what is still missing: one build of KataGo and
three networks. Files come from the projects themselves, over HTTPS, and are checked against a known SHA-256 hash.

| What | What it is for | From | Size |
| --- | --- | --- | --- |
| KataGo for Linux | the engine | github.com/lightvector/KataGo | about 43 MB |
| KataGo for Windows | the engine | github.com/lightvector/KataGo | about 6 MB |
| Quick network | the score graph and territory at once | media.katagotraining.org | 5 MB |
| Strong network | judges your moves | media.katagotraining.org | 98 MB |
| Human network | plays like a person of a rank | github.com/lightvector/KataGo | 99 MB |

There is a build for graphics cards and two for processors. The app recommends one for your computer.

KataGo has no official download for **macOS** and for **Linux on ARM**, such as a Raspberry Pi. So the app for these computers has KataGo and the quick network inside. The score graph and the territory work at once,
without the internet. The strong and the human network are still downloads.

The app takes the first engine it finds: the program you chose in Settings, one you downloaded in the app, the one inside
the app, then one that is installed on your computer.

Collections of professional games come from [Andries Brouwer's page at CWI Amsterdam](https://homepages.cwi.nl/~aeb/go/games/).
They range from 65 KB to 48 MB for the whole database, and you choose which ones to get. He writes that he claims no
rights on the collection.

## Models

A model is optional. Without one, everything works except asking questions. Choose one in Settings:

- **Your Claude plan**, through the `claude` command. Install [Claude Code](https://claude.com/claude-code) and run
  `claude auth login`.
- **Your ChatGPT plan**, through the `codex` command. Install [Codex](https://developers.openai.com/codex/cli) and run
  `codex login`. The app switches off what Codex could do on your computer, and asks you to update a Codex that is too old
  for that. Version 0.157 is new enough, 0.144 is not.
- **An API key** for Google AI Studio, OpenRouter or DeepSeek. The key is kept in your system's keychain.
- **A model on your own computer**, through [Ollama](https://ollama.com) or [LM Studio](https://lmstudio.ai), or any
  other address that speaks the same protocol as OpenAI's chat API.
- **None.**

Questions count against the limits of your plan, or cost money with an API key. The two plans use only your sign-in: an API
key that is set in your environment is not passed on to Claude Code or Codex.

## Privacy

There is no account and no tracking, and Sidestone has no server of its own. Your games, notes, answers and settings are
files on your computer, and KataGo runs there too. These are the times when something leaves it:

| When | Who gets it | What they get |
| --- | --- | --- |
| You ask a question | the model you chose | your question, your level, the board and recent moves, the engine's facts, recent notes and answers, and the names, event and result in the game record. The names you type for a game of two people are not sent. The model can look up other moves of the open game |
| The coach writes a note, **if a model is chosen** | the model you chose | the note, the facts about that move and your level, to reword it. **This happens without a question.** You can turn it off in Settings |
| The app starts, or you open the model settings | Claude Code or Codex, if installed | whether you are signed in and which models you have. These programs may contact their makers |
| You save an API key | that provider | the key, to check it and list the models |
| You search OGS or fetch a game | online-go.com | the name you typed, or the number of the player or game |
| Once a day while the app runs, from the second day on, **unless you turn it off** | GitHub | nothing but the name and version of the app. It asks which version is the newest |
| You press a download button | GitHub, katagotraining.org or cwi.nl | which file you want |

Every server also sees your internet address, as with any website. Requests to game sites carry only the app's name and
version. Comments in game files are never sent to a model. A local model keeps everything on your computer.

## Install

Download the file for your computer from [Releases](https://github.com/uncrayon/sidestone/releases):

- **macOS**: the `.dmg`. `aarch64` is for Apple silicon (M1 and later), `x64` for Intel Macs. It needs macOS 13 or newer.
  Do not take `x64` for Apple silicon: before macOS 15 the KataGo inside it can't run there.
- **Windows**: the `-setup.exe`. Windows may say that it protected your PC, because the app is not signed there yet. Choose
  "More info", then "Run anyway".
- **Linux**: `.deb` for Ubuntu and Debian, `.rpm` for Fedora, or the `.AppImage`. The packages with `arm64` or
  `aarch64` in the name are for ARM, such as a Raspberry Pi. They need a system as new as Ubuntu 22.04.

**A slow or empty window on Linux.** Sidestone looks for a graphics card it may use
(`/dev/dri/renderD*`). Without one it sets `WEBKIT_DISABLE_DMABUF_RENDERER=1`, a switch of WebKit, which draws the window.
That way takes much less memory and processor time there. With a card it changes nothing. You can choose yourself, and the
app then keeps your choice:

```sh
WEBKIT_DISABLE_DMABUF_RENDERER=1 sidestone   # the plain way, also with a card: try it when the window stays empty
WEBKIT_DISABLE_DMABUF_RENDERER=0 sidestone   # WebKit's usual way, also without a card
```

## Updates

Once a day Sidestone asks GitHub which version is the newest. Nothing opens by itself, and nothing is downloaded or
installed before you say so. What you see depends on what you are doing:

- **In a game:** a button "Update" at the top of the window.
- **Between games:** a line above the board.
- **After you chose "Later":** only a dot on the main menu, for three days.

All three lead to the same page, which says what is new. From there the Mac app, the Windows app and the AppImage install
the new version and open again with your game. For a `.deb` or `.rpm` your browser downloads the file and you install it. "Skip this version" keeps quiet
until the next one. You can turn the daily question off at the first start, or later under "About and licences".

An app only installs a package that is signed with the project's own key, for that version. Versions 0.1.0 and 0.2.0 do
not look for updates yet: to get a newer one, download it once by hand.

## Run it from source

You need:

- [Node.js](https://nodejs.org) 22.12 or newer (an even version)
- [Rust](https://rustup.rs) 1.94 or newer
- the system packages for your computer, below. Tauri has a [full list](https://v2.tauri.app/start/prerequisites/)

**Linux** (Debian, Ubuntu)

```sh
sudo apt install build-essential curl file pkg-config libwebkit2gtk-4.1-dev librsvg2-dev libdbus-1-dev libssl-dev libxdo-dev
```

KataGo's official Linux build needs glibc 2.34 and OpenSSL 3, so Ubuntu 22.04 or newer. To save an API key you need a
keychain such as GNOME Keyring or KWallet.

**macOS**: `xcode-select --install`, then `brew install katago`. A build of your own has no KataGo inside. The one in the
releases comes from [scripts/build-katago.sh](scripts/build-katago.sh).

**Windows**: the Microsoft C++ Build Tools with "Desktop development with C++", and WebView2, which Windows 11 already has.

Then, on every system:

```sh
git clone https://github.com/uncrayon/sidestone.git
cd sidestone
npm ci
npm run tauri dev
```

The first build takes several minutes. `npm run tauri build` makes an installer for your own system.

A Mac app you build yourself is not notarized. If macOS refuses to open it, choose "Open Anyway" in System Settings,
Privacy & Security.

## Tests

```sh
npx vitest run           # interface
npx tsc --noEmit         # types
cargo test --workspace   # everything in Rust
```

The tests that need a real engine say that they are skipped, and pass, unless you point to one:

```sh
SIDESTONE_KATAGO=/path/to/katago SIDESTONE_NETS=/folder/with/the/three/networks cargo test --workspace
```

On Linux, unpack the official KataGo first with `./katago --appimage-extract` and name `squashfs-root/AppRun`: two tests count
processes, and the packed file starts one more. The networks must keep their original file names. `crates/engine/tests/katago.rs` lists them.

`npm run dev` shows the interface in a browser at `localhost:1430`, with example data and no engine.

## Releases

`.github/workflows/release.yml` builds the installers. Start it by hand to try them, or push a tag such as `v0.2.0` that
matches `package.json` to get a draft release. Its text comes from `docs/releases`, so write that first.

For macOS and for Linux on ARM it first builds KataGo with `scripts/build-katago.sh` and puts it into the app with
`src-tauri/tauri.engine.conf.json`. The script names every source by its SHA-256 hash and stops when the program needs a
library that is not part of the system. At the end the workflow opens each of these packages on a computer without
Homebrew and has the engine inside look at a position. On the Macs, one of them with an Intel processor, it
also opens the app and plays (`scripts/check-window.sh`). The pictures of that stay with the run.

To make such an app on your own Mac or ARM machine:

```sh
scripts/build-katago.sh aarch64-apple-darwin
npx tauri build --config src-tauri/tauri.engine.conf.json
```

`sidestone --check-engine` says whether the app finds the engine inside it, and whether that one works.

The Mac app is signed and notarized when the repository has these five secrets. With none of them it is built unsigned.

| Secret | What it is |
| --- | --- |
| `APPLE_CERTIFICATE` | a Developer ID Application certificate with its private key, exported as `.p12`, in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | the password of that `.p12` |
| `APPLE_API_ISSUER` | the Issuer ID in App Store Connect, Users and Access, Integrations |
| `APPLE_API_KEY` | the Key ID of a team key with Developer access |
| `APPLE_API_KEY_P8` | the text of that key's `.p8` file |

### The key for updates

The app installs a new version by itself only when it was signed with one key. The public half is in
`src-tauri/tauri.conf.json`, the private half is a secret of the repository. Without the public half the app still tells people about a new version, but they
install it themselves.

| Secret | What it is |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | the private half, made with `npx tauri signer generate` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |

**Keep a copy of the private half and its password in a safe place.** Without them no app that is out there can install an
update again, and everybody has to download the next version by hand. Who has both could sign a false update.

At the end the workflow writes `latest.json` (`scripts/latest-json.mjs`), after it has checked every signature with the
public half. The apps see it as soon as you publish the draft. A release must be marked as the latest one for that.

## How the project is laid out

| Folder | What is in it |
| --- | --- |
| `src/` | the interface, in React |
| `src-tauri/` | the desktop app: the open game, settings and commands |
| `crates/core/` | rules, ladders, phases, coach notes, the check of model answers, SGF |
| `crates/engine/` | KataGo: downloads, analysis, the opponent |
| `crates/library/` | saved games, collections, OGS |
| `crates/ai/` | Claude, Codex, API keys and the lookups a model may do |
| `docs/` | [how the parts work together](docs/ARCHITECTURE.md) and [what we measured about the engine](docs/ENGINE-NOTES.md) |

## Related projects

Sidestone is not the first of its kind. Look at these too, one of them may suit you better. The descriptions follow what
each project's page said in December 2026.

- [KaTrain](https://github.com/sanderland/katrain): analyse games and play with feedback from KataGo. It finds the moves
  that cost the most points, and it can take back bad moves in a teaching game. Sidestone owes it the idea of judging
  moves by points lost and offering another try, and the default limits of 6 and 12 points.
- [KaTrain Studio](https://github.com/jomonylw/katrain-studio): the closest to Sidestone. A Tauri desktop app built on
  KaTrain, with KataGo, human-like opponents and a language-model coach that works from KataGo's evidence. It also has
  puzzles made from your mistakes.
- [GoAgent](https://github.com/wimi321/GoAgent): a desktop workbench for students and teachers. KataGo is the source of
  truth and a language model is the teacher. It keeps a profile of the student and makes training plans.
- [gogoai](https://github.com/bachy/gogoai): reviews your games with a language-model coach whose readings are verified
  with KataGo. It fetches and analyses your OGS games in the background.
- [EchoGo](https://github.com/yiqiu-go/yiqiu-go.github.io) (弈秋, in Chinese): KataGo works out each move, and a model on
  your own computer explains it. The explanation is checked against the facts before you see it.

## Thanks

To David J Wu and everyone who works on [KataGo](https://github.com/lightvector/KataGo) and
[its training](https://katagotraining.org/), to Sander Land for KaTrain, to Andries Brouwer for his collection of games,
and to Online Go Server for its open game records. None of them is connected with Sidestone or endorses it.

## License

[MIT](LICENSE). Parts made by others are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The app shows both, with
the licence texts of its Rust packages and of the KataGo inside it, under "About and licences" in the main menu.
