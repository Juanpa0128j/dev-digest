# Architecture

Dev Digest is two processes with one narrow contract between them.

```
omarchy-shell (QML)                          devdigest-core (Rust)
  Service.qml  ── NDJSON over a Unix socket ──  dispatch.rs
  BarWidget.qml                                 store/    (SQLite, WAL)
  Panel.qml                                     news.rs   (HTTP, feeds)
  Desktop.qml                                   scheduler.rs (pure SM-2)
```

The split is a safety boundary first and a language choice second. Every line of
plugin QML runs unsandboxed inside the process that draws the whole desktop: a
panic, a blocking call or a runaway loop there takes the bar down with it. The
daemon owns the network, parsing, scheduling and disk, and can only be reached
through one local socket.

## Process lifecycle

1. `Service.qml` tries to connect to `$XDG_RUNTIME_DIR/devdigest.sock`.
2. If the connect fails, it spawns:
   `devdigest-core --socket <path> --corpus <plugin>/corpus --idle-exit 90`.
3. The daemon binds the socket with mode `0600`. If another instance already
   owns the path, the new one exits; a stale socket left by a killed daemon is
   detected and replaced.
4. `hello` is answered in milliseconds. A link still silent after two seconds is
   treated as a failed spawn, and the client backs off (1 s doubling to 15 s).
5. With no connected clients for 90 seconds the daemon exits. The next open
   starts it again.
6. A generation worker consumes jobs from a channel. Every UDS daemon starts it,
   even before a provider is configured, so enabling one from the settings page
   takes effect immediately; the socket handler never waits on the model.

The QML side never treats the socket file's existence as proof of life: a killed
daemon leaves the file behind, so the client always connects first and spawns
only after a failed connect.

On transport loss the client drops every pending request and callback. Replies
are matched to requests by id, so a late reply is printed and discarded rather
than attributed to a newer request.

## Wire protocol

One JSON object per line, UTF-8, newline terminated, 1 MiB per line. `v` must be
1; `id` may be null only when the line could not be parsed. Unknown params are
ignored. A malformed line gets an error response and never closes the
connection.

| Method | Params | Result |
|---|---|---|
| `hello` | — | name, version, protocol, caps, pid, started_at_ms |
| `ping` | — | `{pong, now_ms}` |
| `state.get` | `{new_per_day}` | due, unread, stale_sec, reviews_7d, streak_days, version, uptime |
| `lesson.next` | `{new_per_day}` | next card + due + new_remaining |
| `lesson.reveal` | `{card_id}` | answer + explanation; records nothing |
| `lesson.grade` | `{card_id, grade, elapsed_ms}` | updated schedule |
| `corpus.reload` | — | loaded/added/updated/removed/skipped |
| `feed.list` | `{limit, mark_seen}` | items + unread before marking |
| `feed.refresh` | — | `{accepted}` |
| `feed.touch` | `{item_id}` | `{created}`; schedules a recall card for that item |
| `reminder.claim` | `{new_per_day}` | `{claimed, due, unread}` |
| `generate.run` | `{topic?, count?}` | `{accepted}`; the worker does the network call |
| `inbox.list` | `{limit}` | pending cards + pending count |
| `inbox.approve` | `{card_id}` | `{approved}`; moves a pending card into the queue |
| `card.dismiss` | `{card_id}` | `{dismissed}`; deactivates a non-authored card |
| `settings.get` | — | provider, base URL, model, topics, per_day, has_key |
| `settings.set` | `{provider, model, api_key?, base_url?, topics?, per_day?}` | validated view; writes the file and applies live |

Errors carry `{code, message}`: `bad_request`, `unsupported_version`,
`unknown_method`, `line_too_long`, `invalid_params`, `no_lessons`,
`unknown_card`, `bad_grade`, `internal`.

`--stdio` runs the same dispatcher over stdin/stdout with no socket. Tests and
scripts use it to exercise the real handlers without the shell.

## State and storage

SQLite in `~/.local/state/omarchy/devdigest/state.db`, WAL, migrations keyed by
`PRAGMA user_version` (currently v4).

| Table | Purpose |
|---|---|
| `cards` | one row per card: track, concept, source, content hash, lesson JSON, active, origin, pending |
| `schedule` | per card: ease, interval, reps, lapses, due, first/last review |
| `reviews` | append-only history: card, grade, elapsed, timestamp |
| `sources` | per feed: ETag, Last-Modified, last fetch, last error |
| `items` | news items: source, canonical URL, title, summary, published, weight, seen |
| `meta` | small key/value state (schema version, reminder day) |

Corpus loading is idempotent by lesson id and content hash: a changed file
updates the card, a removed file deactivates it, and neither schedules nor
reviews are ever deleted. Renaming an id creates a new card; the old one is
deactivated.

### Card kinds and origins

`cards.origin` records where a row came from, and `lesson_json.question.type`
records how the reader presents it.

| Origin | Kind | Enters via | Scheduling |
|---|---|---|---|
| `authored` | `choice` | `corpus/` on startup | new-card allowance |
| `import` | `recall` | `--import` | new-card allowance |
| `feed` | `recall` | `feed.touch` | review due next day |
| `generated` | `choice` | `generate.run` | nothing until `inbox.approve` |

A `recall` question has an empty `options` array and `answer: 0`; its `explain`
is the text revealed. The panel skips option selection and reveals the answer on
`Enter`, then uses the same grade path.

Origin is load-bearing in three places:

1. `corpus.reload` deactivates only `origin='authored'`, so runtime cards survive
   a reload.
2. Only `feed` rows are excluded from the new-card allowance, because a pill is a
   review of something you already read.
3. A feed pill is inserted with `reps = 1` and `due_at = now + 1 day`, so it
   appears as a due review rather than competing for `newPerDay`.
4. Generated cards are inserted with `pending = 1` and no schedule row at all;
   every scheduler query filters `pending = 0`. Approving clears the flag and
   creates the schedule in one transaction.

Imports are deduplicated by the SHA-256 of the prompt: importing the same file
twice adds nothing. Feed pills use `feed:<item id>`, so the same headline cannot
create two cards. `--import` accepts JSON, CSV/TSV and the Coding-Flashcards
Markdown shape; `docs/SOURCES.md` covers where those decks come from.

### Scheduling

`scheduler.rs` is pure: no I/O, no clock. The caller supplies `now_ms`, which
makes every transition testable.

| Grade | SM-2 quality | Effect |
|---|---|---|
| Again | 0 | reps 0, interval 0, lapse +1, due in 10 minutes |
| Hard | 3 | ease −0.14, interval grows by 1.2× |
| Good | 4 | interval 1 day, then 6 days, then ×ease |
| Easy | 5 | ease +0.1, interval 1, 6, then ×ease ×1.3 |

Ease never drops below 1.3. Due counts are `due_review_count + new_allowance`,
where the allowance is `newPerDay` minus cards first reviewed today. New cards
come from the track with the fewest cards introduced today, so any number of
tracks (rust, c, cpp, agents, swe, architecture) round-robins instead of one
subject dominating.

## News pipeline

Eleven keyless sources, each with its own `every_secs` (CISA 6 h, arXiv 60 min,
the rest 15–30 min). A background task wakes every 15 minutes, fetches only the
sources that are due, and runs at most four fetches at once.

Every fetch is conditional: ETag and Last-Modified are stored per source, and a
`304` keeps the previous items. Bodies are capped at 5 MiB. A failed source
records the error and leaves its items in place.

Items are deduplicated by the SHA-256 of a canonicalised URL. Retention drops
anything older than 30 days, keeps at most 100 rows per source and 1000 overall;
ranking is `published_at DESC, weight DESC, id ASC`. Unread means "unseen and
published in the last seven days". Opening the popup marks the batch seen and
reports the count from before marking — the clear-on-open model.

A manual refresh (`r`, or right-clicking the glyph) bypasses the per-source
timers; the 15-minute tick does not.

## Generation

Optional. Two providers:

| Provider | Request |
|---|---|
| `openai_compatible` | `POST {base_url}/chat/completions` |
| `opencode` | `POST https://opencode.ai/inference/go/openai/v1/chat/completions` |

OpenCode mode calls the **remote** API directly; no local `opencode` process is
involved. It sends the bearer key and a stable `x-opencode-session` header (the
Go endpoint uses it for routing and prompt caching). The session id is stored in
the config and derived from the config path when absent, so it survives restarts.

Config lives in `generator.json` (0600) and is held in `AppState` behind a
`Mutex`. `settings.get` returns a view without the key; `settings.set` validates
the form, writes the file atomically with mode 0600, and swaps the in-memory
config, so no restart is needed. The job channel is created even when no provider
is configured, so enabling one later works immediately.

The request is one chat completion per topic. `generate.run` only enqueues; a
worker makes the calls one topic at a time and inserts the results as `pending`.

Every field is untrusted and checked before storage: concept ≤120 characters,
body 15–160 words, prompt 10–160 characters, exactly four distinct options of
≤90 characters, `answer` in 0..3, explain 10–600 characters. Duplicates inside a
response are dropped and ids are `gen:<hash(topic+prompt)>`, so the same card
cannot be stored twice. A wrong card is still possible; that is what the inbox
is for.

`per_day` caps generated cards per local day in `meta`. The key is never logged;
provider errors carry the URL and a truncated body.

## QML surfaces

**Bar widget** — one glyph, a due badge, a tooltip, and the popup loader. It
pushes `newPerDay`, `desktop` and `notifyDaily` into the service whenever the bar
injects settings.

**Popup** — a `KeyboardPanel` whose content is a lazily built `Component`; the
reader state machine (`loading → reading → revealed → graded | empty | offline`)
lives in `Panel.qml`, and `LessonView.qml` only renders a phase. Because the
content is a separate component scope, the panel root cannot see the views' ids;
the content root exposes `viewHeight`, which the panel uses to size the
flickable.

Tabs: `LESSONS` and `NEWS` share one card. `Tab` switches. All dynamic text is
`Text.PlainText`; news links are opened only when they are `https`.

The reader has two card shapes. A `choice` card shows four options and a `WHY`
block after the pick. A `recall` card shows no options, reveals the answer under
`ANSWER` on `Enter`, and then offers the same four grades. The panel's `isRecall`
binding decides whether the reveal needs a selection first.

Opening a headline in `NEWS` calls `feed.touch` before `Qt.openUrlExternally`, so
the pill is recorded whether the link opens or not.

**Inbox** — the third tab. It lists pending generated cards with the answer
already marked, because the decision is whether to trust the card. `a`/`Enter`
approves, `x` discards, `g` asks the daemon for a batch. It reloads on connect and
while a generation is in flight, and shows the pending count in the header.

**Settings** — the fourth tab. Provider buttons switch between OpenCode and an
arbitrary OpenAI-compatible endpoint; the fields are model, key, topics and the
daily cap, plus a base URL only for the latter. While a field has focus,
`PanelKeyCatcher.blocked` forwards every key to it, so typing does not trigger
`j`/`k`/`g`. Saving writes the file and applies it live; the key field is blank
on every load because the reply never contains it.

**Desktop dashboard** — `Service.qml` loads `Desktop.qml` in a `Loader` gated by
the `desktop` setting. `Desktop.qml` creates one `PanelWindow` per output on
`WlrLayer.Bottom`, full-screen, `color: "transparent"`, `exclusionMode: Normal`
with `exclusiveZone: 0`, and `mask: Region {}` — an empty input region, so no
click ever lands on it. The tiles are read-only bindings over the service
snapshot. It is deliberately not a `panel` entry point: a plugin with both
`bar-widget` and `panel` kinds is owned by the panel loader, which would stop
`omarchy-shell shell toggle jp.devdigest` from reaching the popup.

**Reminder** — opt-in. The service calls `reminder.claim` at startup and every
15 minutes. The core claims at most one reminder per local day, only when
something is due, and stores the day in `meta` so a shell restart cannot repeat
it. The notification's click action is `omarchy-shell shell toggle jp.devdigest`.

## Security properties

- The socket is a Unix socket, mode `0600`, same user only. Nothing listens on
  TCP.
- The daemon is built from the checkout; `install` downloads no code.
- `omarchy plugin validate` rejects symlinks inside the plugin, so Cargo's
  `target/` lives outside the folder.
- Lesson bodies and news titles are rendered as plain text. Nothing is evaluated
  as HTML or Markdown.
- External links are limited to `https` before `Qt.openUrlExternally`.
- No credentials or LLM calls by default. The only network traffic is the fixed
  feed list, plus the configured generator endpoint when you enable it.
- `--import` reads a local file given on the command line. It opens the same
  SQLite database as the daemon (WAL allows the concurrent writer), writes cards,
  and exits without binding a socket.
- The generator key is a file-read secret, mode 0600. Nothing is sent except the
  topic prompt; no card text or review history leaves the machine.
- `settings.get` never returns the key. `settings.set` accepts it, writes it
  once, and the reply is the same keyless view. The UI field is always blank.
- A base URL must be `https`, or `http` only for localhost, so a bearer key is
  never sent over plain HTTP to a remote host.
- Model output is treated as untrusted text: it is cleaned, bounded, validated,
  rendered with `Text.PlainText`, and cannot reach the scheduler until approved.

## Failure modes

| Failure | Behavior |
|---|---|
| socket stale | client connects first; on failure spawns a new daemon |
| daemon crashes | pending callbacks dropped, reconnect with backoff |
| feed 304 | previous items kept, ETag updated |
| feed 5xx / timeout | error recorded, items kept, retried when due |
| malformed protocol line | error response, connection stays open |
| corpus file malformed | skipped with a count, other lessons still load |
| import file malformed | the command exits non-zero and prints the reason; nothing is written |
| import contains a duplicate prompt | that card is skipped, the rest are stored |
| feed item has no summary | no pill is created; the item is still marked seen |
| generator not configured | `generate.run` returns `not_configured`; the rest works |
| provider 4xx/5xx or timeout | that topic's error is recorded; other topics still store |
| model returns invalid JSON | no cards from that topic; the reason is logged |
| settings invalid | `settings.set` returns `invalid_params`; the file is untouched |
| SQLite locked | WAL allows the read path to continue; writes retry on next call |
| panel opened offline | reader shows "core offline" and keeps the last card if any |

## Tests

- `src/*` unit tests cover parsing, protocol, SM-2 transitions, corpus loading,
  store migrations, feed dedupe/retention and dispatch errors.
- `tests/` holds the end-to-end stdio smoke tests and corpus fixtures.
- `./dev check` runs `cargo fmt --check`, clippy with `-D warnings`, all tests and
  `omarchy plugin validate`.

Not covered by automated tests: layer-shell behavior, QML focus/key routing and
the visual result. Those were checked by hand (see `docs/REVIEW.md`).
