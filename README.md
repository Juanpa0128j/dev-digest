# Dev Digest

[![CI](https://github.com/Juanpa0128j/dev-digest/actions/workflows/ci.yml/badge.svg)](https://github.com/Juanpa0128j/dev-digest/actions/workflows/ci.yml)

A quiet Omarchy shell plugin that teaches one short software lesson at a time,
keeps a small curated stream of developer news nearby, and holds generated cards
in an approval inbox until you accept them. Four pages: Lessons, News, Inbox and
Settings. No accounts, and no keys or model calls unless you enable the optional
generator. The authored lessons are plain files in this repository; the news is
fetched from eleven public feeds.

| Lesson reader | News | Inbox |
|---|---|---|
| ![Lesson reader](docs/images/reader.png) | ![News tab](docs/images/news.png) | ![Inbox review](docs/images/inbox.png) |

- **Bar widget** — glyph, due badge, tooltip with due + unread.
- **`LESSONS`** — the due card. `j`/`k` browse the due/new queue, `h`/`l`
  move the answer, and `1`–`4` grade.
- **`NEWS`** — ranked headlines from eleven public feeds. Opening one schedules
  a recall card for tomorrow.
- **`INBOX`** — generated cards waiting for review. `g` generates, `a` approves,
  `x` discards, and `c` cancels queued batches.
- **`SETTINGS`** — provider, model, topics, cards per batch and a write-only key.
- **Dynamic cards** — `devdigest-core --import` loads a deck, and the optional
  generator appends new cards to the inbox.
- **Desktop dashboard** — three ambient tiles on the wallpaper, off by default.
- **Daily reminder** — opt-in notification, at most once per local day.

The scheduling is SM-2 with four grades. Everything is local by default; the
only network traffic is the news refresher, plus the generator endpoint if you
enable it.

## Requirements

- Omarchy with `omarchy-shell` (the plugin uses `Panel`, `Style`, layer shell and
  the plugin registry).
- Rust 1.85 or newer and Cargo, to build the daemon from source (edition 2024).
  The bundled SQLite needs a C compiler such as `gcc`.
- A network connection for news. Lessons work offline.

## Install

Omarchy plugins never run a build step, so the QML comes from git and the Rust
daemon is built locally.

### From the marketplace

```bash
omarchy plugin add https://github.com/Juanpa0128j/dev-digest --enable
cd ~/.config/omarchy/plugins/io.github.juanpa0128j.dev-digest
./install --restart
```

The bar shows "core not built" until `./install` finishes. If you added the
plugin without `--enable`, run `omarchy plugin enable io.github.juanpa0128j.dev-digest right` after
the build.

### From a checkout

```bash
./install --enable --restart
```

`./install` builds `devdigest-core` and copies it to `~/.local/bin/`. It never
downloads a binary. `--enable` links this checkout into
`~/.config/omarchy/plugins/io.github.juanpa0128j.dev-digest`, enables it on the right of the bar, and
validates the manifest. If the checkout is already the plugin folder (the
marketplace layout), `--enable` skips the link and just enables the plugin.
Without `--restart`, restart the shell yourself:

```bash
omarchy restart shell
```

Installing only the binary is `./install`; only the plugin link is
`./install --link`.

### Update

```bash
omarchy plugin update io.github.juanpa0128j.dev-digest
cd ~/.config/omarchy/plugins/io.github.juanpa0128j.dev-digest
./install --restart
```

The QML and the daemon ship together, so rebuild after every update. An old
daemon answers `unknown_method` for the new calls until it is rebuilt; the panel
shows that error.

### Uninstall

```bash
omarchy plugin remove io.github.juanpa0128j.dev-digest     # marketplace or cloned install
rm ~/.local/bin/devdigest-core
```

For a checkout linked with `--enable`:

```bash
./install --uninstall                 # disable the plugin and unlink the checkout
rm ~/.local/bin/devdigest-core
```

The database is left in place. Delete `~/.local/state/omarchy/devdigest/` to
remove your review history too.

## Using it

Click the head glyph on the bar. The popup remembers which tab you left it on
for the session.

| Key | Lessons | News | Inbox |
|---|---|---|---|
| `j` / `k`, up/down | previous / next lesson | move the selection | previous / next card |
| `h` / `l`, left/right | move the answer | — | — |
| `Enter` | pick, then reveal / next | open the headline | approve the card |
| `1`–`4` | pick an option, then grade | — | — |
| `a` | — | — | approve |
| `x` | — | — | discard |
| `g` | — | — | generate |
| `c` | — | — | cancel queued jobs |
| `Tab` | cycle tabs | cycle tabs | cycle tabs |
| `r` | reload the card | force a feed refresh | reload the inbox |
| `Esc` | close | close | close |

In `SETTINGS`, `Tab` moves between fields, `Enter` saves, `Esc` leaves the
field, and `r` reloads the saved values.

The grade keys are **1 Again, 2 Hard, 3 Good, 4 Easy**. Picking an answer is
rehearsal; the grade is what the scheduler records.

Recall cards (below) have no options: `Enter` reveals the answer, then the same
four grade keys record it.

Right-clicking the bar glyph refreshes lessons and news without opening the
popup.

### Where cards come from

| Source | How it enters | Schedule |
|---|---|---|
| **Authored** | files in `corpus/` | normal new-card allowance |
| **Feed pill** | open a headline in `NEWS` (Enter or click) | due the next day, never counts against `newPerDay` |
| **Imported deck** | `devdigest-core --import <file>` | normal new-card allowance |
| **Generated** | `g` in `INBOX`, when a key is configured | pending until you approve, then the new-card allowance |

Feed pills and imported decks are **recall cards**: a prompt, no options, and an
answer revealed on `Enter`. Generated cards are full multiple-choice lessons with
a short body, and are invisible to the scheduler until approved.

Opening a headline is the signal: the popup opening the news tab does not create
cards, so skimming the list costs nothing. If an item has no summary in the feed,
no pill is created.

#### Importing a deck

```bash
# CSV/TSV: prompt, answer[, source]. An optional header row is skipped.
devdigest-core --import my-cards.csv

# JSON: an object with a deck name, or a bare array of cards.
devdigest-core --import my-cards.json

# Markdown: the Coding-Flashcards shape (`---` between cards, `. . .` between
# question and answer). Repeat the flag to import several files.
devdigest-core --import rust.md --import c.md
```

```json
{"deck": "rust",
 "cards": [{"prompt": "What does `?` do?",
            "answer": "Propagates the error to the caller.",
            "source": "https://doc.rust-lang.org/book/"}]}
```

HTML from Anki-style exports (`<b>`, `<div>`, `&nbsp;`) is flattened to plain
text. Cards are deduplicated by prompt, so importing the same file twice is a
no-op. `file: imported N cards (M skipped)` is printed and the command exits; it
does not touch the running daemon or the socket.

#### Seeding from a public deck

```bash
./import-decks              # Rust (557) + C (46) from Coding-Flashcards
./import-decks v1.2.0       # pin a release
```

The script fetches the upstream Markdown decks at runtime; nothing is bundled in
this repository. The Rust deck is MIT. The C deck upstream has no license file,
so treat it as personal use. See [`docs/SOURCES.md`](docs/SOURCES.md) for the
rest of the sources considered and why there is no single feed.

#### Generating cards

Optional, and off until you configure a provider. Cards land in **INBOX** as
pending; nothing enters the schedule until you approve it.

Open `SETTINGS` in the popup (the fourth tab) and pick a provider:

| Provider | What it calls | Key |
|---|---|---|
| **OpenCode** | `https://opencode.ai/inference/go/openai/v1` (remote) | a personal API key from `opencode.ai/console` |
| **OpenAI-compatible** | any `{base_url}/chat/completions` | that provider's key |

OpenCode mode does **not** use the local OpenCode client. The daemon calls the
remote API directly and adds the `x-opencode-session` header the Go endpoint
asks for. Use the model id (`deepseek-v4.1-flash`), not `opencode-go/...`.

Fill in the model, key, topics (comma separated) and cards per batch, then Save.
The key is write-only: the field always starts blank, a saved key shows as
"leave blank to keep", and the settings reply never returns it. Saving writes
`~/.config/omarchy/devdigest/generator.json` with mode `0600` and applies it
immediately, no restart.

The same file can be written by hand:

```json
{
  "provider": "opencode",
  "model": "deepseek-v4.1-flash",
  "api_key": "...",
  "topics": ["rust", "c", "cpp", "agents", "swe", "architecture"],
  "per_batch": 6
}
```

Use `"provider": "openai_compatible"` with a `"base_url"` for OpenAI, OpenRouter,
Groq or a local server. Environment overrides: `DEVDIGEST_LLM_API_KEY`,
`DEVDIGEST_LLM_BASE_URL`, `DEVDIGEST_LLM_MODEL`, plus
`DEVDIGEST_GENERATOR_CONFIG` to move the file and `DEVDIGEST_OPENCODE_BASE` for
an advanced endpoint override.

Then open `INBOX` and press `g`. `per_batch` is how many cards each `g` asks
for; batches append to the existing pending list. The queue is stored in SQLite,
so a batch keeps running after you close the popup and resumes after a shell
restart. `c` cancels queued batches; the one already running is allowed to
finish and still lands in the inbox. In the inbox, `Enter` or `a` approves a
card into the new-card queue, `x` discards it for good, and `j` / `k` move.
Without a configured key the generator stays off; everything else keeps working.

Each request lists up to twenty existing cards for the topic as "do not repeat
these". Cards whose question then matches one already in your library are
dropped, ignoring case and punctuation (C, C++ and C# stay distinct), and a
reply that is nothing but repeats is sampled once more. Discarded cards count
too, so a card you rejected does not come back. Imported decks are compared
locally but their text is never quoted to the provider; only this repo's
authored lessons and cards the generator already wrote are listed.

### Widget settings

Set per bar widget in Omarchy's settings:

| Key | Default | Meaning |
|---|---|---|
| `showDue` | `true` | show the due count badge on the glyph |
| `newPerDay` | `3` | how many unseen lessons may enter the queue per day |
| `notifyDaily` | `false` | one reminder per local day when something is due |
| `desktop` | `false` | show the dashboard on the wallpaper |

The daily reminder fires at startup and is re-checked every 15 minutes. The core
records the claim in SQLite, so restarting the shell does not repeat it. Clicking
the notification opens the popup.

### Desktop dashboard

With `desktop` on, three tiles sit at the top-right of the wallpaper: **Today**
(due count and the next concept), **Headlines** (the three newest items with
source and age), and **Progress** (reviews in the last seven days and the current
streak). It lives on the bottom layer with an empty input mask, so it never
covers windows or takes a click. Opening the popup is still the only thing that
marks news seen.

## Data

| Path | Contents |
|---|---|
| `corpus/` | Markdown lessons with YAML frontmatter (8 Rust, 8 software engineering); the authored spine. Imported decks live in SQLite, not here. |
| `~/.local/state/omarchy/devdigest/state.db` | SQLite: cards, schedules, reviews, news, feed cache, generation jobs |
| `~/.config/omarchy/devdigest/generator.json` | optional model endpoint and key, mode 0600 |
| `~/.local/bin/devdigest-core` | the daemon binary |
| `$XDG_RUNTIME_DIR/devdigest.sock` | NDJSON socket, mode 0600 |

The daemon starts on demand from the QML service, exits after 90 idle seconds
(unless a generation batch is queued or running), and reloads the corpus into
the database on start. Editing a lesson keeps its schedule and review history;
renaming its id creates a new card.

## Architecture

```
BarWidget.qml / Panel.qml / Desktop.qml
            │  properties and callbacks
        Service.qml  ── NDJSON over a Unix socket ──  devdigest-core (Rust)
                                                        │
                                                  SQLite + corpus
```

- `Service.qml` owns the socket, reconnect/backoff, spawning the daemon, and the
  snapshot the surfaces read. It strips no state: every request carries an id and
  replies are matched to it.
- `src/dispatch.rs` is the single method table, shared by the socket server and
  `--stdio` mode.
- `src/store/` is the persistence layer: `cards.rs` (schedules, SM-2, reviews),
  `recall.rs` (feed pills and imports), `inbox.rs` (pending generated cards),
  `reminder.rs` (the daily claim), `corpus.rs` (parsing and upserts), `feeds.rs`
  (sources and items), `schema.rs`, `types.rs`, `tests.rs`.
- `src/deck.rs` parses `--import` files (JSON, CSV, TSV, Markdown).
- `src/generate.rs` is the optional generator: provider config, prompt, settings
  merge and field validation.
- `src/generate/client.rs` holds the two transports: OpenAI-compatible HTTP and
  the OpenCode remote endpoint.
- `src/news.rs` is the refresher: 11 sources, conditional GET, per-source
  throttles, four fetches in flight, 5 MiB body cap, canonical-URL dedupe.

Protocol methods: `hello`, `ping`, `state.get`, `lesson.next`, `lesson.queue`,
`lesson.reveal`, `lesson.grade`, `corpus.reload`, `feed.list`, `feed.refresh`,
`feed.touch`, `reminder.claim`, `generate.run`, `generate.cancel`, `inbox.list`,
`inbox.approve`, `card.dismiss`, `settings.get`, `settings.set`.

Details live in the docs:

| Document | Contents |
|---|---|
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | process lifecycle, protocol, storage, SM-2, news pipeline, generation, QML surfaces, security, failure modes |
| [`docs/REVIEW.md`](docs/REVIEW.md) | a reviewer's route through the code, invariants, risk areas, known gaps |
| [`docs/PLAN.md`](docs/PLAN.md) | product decisions, protocol history, milestones |
| [`docs/CORPUS.md`](docs/CORPUS.md) | lesson file schema and writing rules |
| [`docs/SOURCES.md`](docs/SOURCES.md) | where ready-made cards come from, licenses and coverage gaps |
| [`docs/FEEDS.md`](docs/FEEDS.md) | news sources, weights, throttles |

## Development

```bash
./dev build      # debug build (target stays outside the plugin folder)
./dev test
./dev clippy
./dev check      # fmt --check, clippy, tests, manifest validation
./dev release
./dev run        # --stdio-less daemon on /tmp/devdigest-dev.sock, no idle exit
```

`omarchy plugin validate .` rejects any symlink inside the plugin folder, which
is why Cargo's `target/` lives in `~/.cache/devdigest/target` and the checkout
itself is symlinked into the plugins directory.

To exercise the protocol without the shell:

```bash
printf '%s\n' '{"v":1,"id":1,"method":"state.get","params":{"new_per_day":3}}' \
  | devdigest-core --stdio --db /tmp/dd.db --corpus ./corpus
```

## News sources

Hacker News, Lobsters, CISA KEV, Krebs on Security, The Record, BleepingComputer,
LWN, the Rust blog, Simon Willison, the Hugging Face blog and arXiv cs.AI. See
`docs/FEEDS.md` for URLs, weights and throttles. Unread means "unseen and
published in the last seven days"; opening the popup clears the batch and reports
what was missed.

## License

MIT.
