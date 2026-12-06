# Dev Digest — architecture of record

Date: 2026-12-03
Status: v1 in progress

## What it is

An Omarchy shell plugin (`io.github.juanpa0128j.dev-digest`) that teaches software engineering, Rust, C/C++,
Python and AI in short daily lessons, and surfaces software/security/AI news.

Two halves, deliberately separated:

- **The shell plugin** (`manifest.json`, `Service.qml`, `BarWidget.qml`, `Panel.qml`,
  later `Desktop.qml`) — QML, loaded into the long-lived `omarchy-shell` process.
- **The core** (`src/`, binary `devdigest-core`) — a Rust daemon that does the network,
  parsing, scheduling and storage work.

## Why Rust is beside the QML, not inside it

An Omarchy plugin is QML. The shell does not load native code, and it should not:
every line of QML runs unsandboxed inside the process that draws the whole desktop.
A panic, a blocking request or a runaway loop there takes the bar down with it.

So the split is a safety boundary first and a language choice second:

```
omarchy-shell
  └── io.github.juanpa0128j.dev-digest (QML)
        ├── Service.qml      owns the socket, spawns the core, caches snapshot
        ├── BarWidget.qml    one glyph + due count, opens the panel
        └── Panel.qml        lesson reader / grading / news
              │
              │ NDJSON over a Unix socket, 0600, same UID only
              ▼
        devdigest-core (Rust)
              ├── tokio        async accept loop + per-connection tasks
              ├── rusqlite     WAL state, migrations
              ├── reqwest      feeds, ETag/Last-Modified caching
              └── feed-rs      RSS / Atom / JSON Feed
```

## Process model

- The shell never starts the core at login. `Service.qml` tries to connect; on a missing
  socket it spawns the binary, then connects.
- One instance only. `devdigest-core` binds the socket; if the path is taken and a
  connect succeeds, it exits 0. If the connect is refused, the socket is stale and is
  replaced.
- Idle exit after 90s with no clients. The shell dying closes the socket, which is the
  common case and needs no special handling.
- If the binary has never been built, the UI says so. It does not loop-spawn.

This is the same lifecycle anishfn's Widgets plugin documents for its companion, and the
same shape Omarchy's own Agents plugin uses with its Python collectors: expensive work
lives in a separate process with its own lifetime.

## Wire protocol (v1)

Newline-delimited JSON. One request, one response. Server events are unsolicited.

```json
{"v":1,"id":1,"method":"hello","params":{}}
{"id":1,"ok":true,"result":{"name":"devdigest-core","version":"0.1.0","protocol":1,"caps":["hello","ping","state.get"],"pid":4242,"started_at_ms":1764740000000}}
{"event":"feed.updated","data":{"new":7}}
```

Errors:

```json
{"id":2,"ok":false,"error":{"code":"unknown_method","message":"no such method: nope"}}
```

Rules: `id` may be null only for a request that could not be parsed; `v` must be 1;
unknown params are ignored; a bad line never kills the connection.

### Methods

| Method | Params | Result | When |
|---|---|---|---|
| `hello` | — | name, version, protocol, caps, pid, started_at_ms | M1 |
| `ping` | — | `{pong: true, now_ms}` | M1 |
| `state.get` | `{new_per_day}` | `{due, unread, pending, stale_sec, reviews_7d, streak_days, core_version, uptime_sec, generator_ready, generator_error, generating, generation_queued, generated_today}` | M5 |
| `lesson.next` | `{new_per_day}` | next due card + queue depth | M2 |
| `lesson.queue` | `{new_per_day, limit?}` | due + new card snapshot for j/k | M11 |
| `lesson.reveal` | `{card_id}` | answer + explanation, records nothing | M3 |
| `lesson.grade` | `{card_id, grade, elapsed_ms}` | updated schedule | M2 |
| `corpus.reload` | — | load stats | M2 |
| `feed.list` | `{limit, mark_seen}` | ranked items + unread before marking | M4 |
| `feed.refresh` | — | refresh accepted | M4 |
| `feed.touch` | `{item_id}` | `{created}`; schedules a recall card | M7 |
| `reminder.claim` | `{new_per_day}` | `{claimed, due, unread}`; one claim per local day | M6 |
| `generate.run` | `{topic?, count?}` | persists a batch, returns `{accepted, job_id}`; the worker calls the provider | M9 |
| `generate.cancel` | `{job_id?}` | cancels queued batches; a running one finishes | M12 |
| `inbox.list` | `{limit}` | pending cards + pending, queued, running, generating, error | M9 |
| `inbox.approve` | `{card_id}` | moves a pending card into the new-card queue | M9 |
| `card.dismiss` | `{card_id}` | deactivates a non-authored card | M9 |
| `settings.get` | — | provider view without the key | M10 |
| `settings.set` | `{provider, model, api_key?, base_url?, topics?, per_batch?}` | validated view; writes and applies live | M10 |

Requests are capped at 1 MiB per line (`line_too_long` past that), and a bad
line never closes the connection.

## Storage

`$XDG_STATE_HOME/omarchy/devdigest/state.db`, SQLite, WAL, `PRAGMA user_version`
for migrations.

```
cards(id, track, concept, source_url, content_hash, lesson_json,
      active, updated_at_ms, origin)          -- origin: authored | import | feed
schedule(card_id PK, ease, interval_days, reps, lapses,
         due_at_ms, first_reviewed_at_ms, last_reviewed_at_ms)
reviews(id, card_id, grade, elapsed_ms, reviewed_at_ms,
        ease_after, interval_after)              -- append-only
items(id, source, url_hash, title, summary, published_at, fetched_at, score)  -- M4
meta(key, value)
```

The lesson itself is stored as JSON so a schema change to a lesson does not
need a migration; only the scheduling columns are relational. Reviews are
never rewritten, and schedule is derived from them, so a scheduler change can
replay history without losing data.

## Learning model

A card is a 60–90 second read plus one retrieval question.

```json
{
  "id": "rust.ownership-move",
  "track": "rust",
  "concept": "Move, not copy",
  "body": "plain text, 2–4 paragraphs",
  "snippet": {"lang": "rust", "code": "…"},
  "question": {"type": "choice", "prompt": "…", "options": ["…"], "answer": 1, "explain": "…"},
  "source_url": "https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html"
}
```

`answer` and `explain` are stored but never sent by `lesson.next`; only
`lesson.grade` returns them. The body is plain text on purpose: it is rendered
with `Text.PlainText`, so a lesson file cannot inject markup or remote images
into the shell.

Scheduler: SM-2 for v1 (ease factor, interval, reps, lapses), behind a `Scheduler` trait
so FSRS can replace it without touching the DB schema. Grades: again / hard / good / easy.
Daily queue: due cards first, then up to `newPerDay` new cards, taken from the
track with the fewest introductions today so any number of tracks round-robins.

A track is a lowercase slug rather than a fixed enum, so `c`, `cpp`, `agents` and
`architecture` need no code change to appear.

Reader flow: one card at a time. Pick an option, reveal the answer and explanation
(`lesson.reveal`, read-only), then self-grade (`lesson.grade`, the scheduler input).
The pick is rehearsal; the grade is the signal.

Dynamic cards reuse the same reader and scheduler with a `recall` question:

```json
{"question": {"type": "recall", "prompt": "What did this cover?", "options": [], "answer": 0,
              "explain": "the revealed answer"}}
```

A feed pill is created by `feed.touch` when a headline is opened, due the next
day and excluded from the new-card allowance. An imported deck is new material
and enters the normal queue. `corpus.reload` only touches `origin='authored'`.

Why SM-2: ~25 lines, fully unit-testable, and the data to fit FSRS parameters does not
exist on day one. Upgrading later is a contained change.

## Surfaces

| Surface | Kind | Behavior |
|---|---|---|
| Bar widget | `bar-widget` | glyph, due badge, tooltip with due + unread, left = panel, right = refresh |
| Panel | loaded by the widget | four tabs: lessons, news, inbox, settings; keyboard driven |
| Desktop card | loaded by the service | dashboard grid on `WlrLayer.Bottom`, empty input mask, off by default |
| Notification | `omarchy-notification-send` | max 1/day, opt-in, action opens the panel |

The desktop surface takes no input by design (`mask: Region {}`, `exclusiveZone: 0`).
Interaction belongs in the panel; the wallpaper stays readable.

## News pipeline

Eleven fixed, keyless sources (see `docs/FEEDS.md`): Hacker News, Lobsters, CISA
KEV, Krebs, The Record, BleepingComputer, LWN, the Rust blog, Simon Willison,
the Hugging Face blog and arXiv cs.AI. The refresher wakes every 15 minutes and
fetches only the sources that are due; slow sources (CISA 6h, arXiv 60m) are
throttled independently.

Conditional GET with ETag/Last-Modified, a 5 MiB body cap, at most four fetches
in flight, a per-source failure that keeps the previous items, and dedupe by the
SHA-256 of a canonicalised URL. Unread means "unseen and published in the last
seven days"; opening the panel marks the batch seen, which is the model the user
chose.

## Milestones

| # | Deliverable | Teaches | Status |
|---|---|---|---|
| M0 | manifest, service, bar widget, panel shell | plugin discovery, kinds, hot reload, bar settings | done |
| M1 | daemon: UDS, NDJSON, hello/ping/state.get, idle exit | tokio, serde, error types, socket lifecycle | done |
| M2 | corpus loader, SQLite, SM-2, lesson.next/grade | data modeling, pure functions, unit tests | done |
| M3 | panel: lesson reader, grading keys | QML models, focus, theme tokens | done |
| M4 | news pipeline: RSS/Atom, ETag cache, ranking | traits, reqwest, rusqlite, integration tests | done |
| M5 | desktop dashboard on the bottom layer | layer shell, input regions, multi-screen | done |
| M6 | notifications, install polish, validate, README | packaging, supply chain | done |
| M7 | recall cards: feed pills, `--import`, schema v3 | schema migration, dedupe, CSV parsing, keeping runtime rows out of reload | done |
| M8 | Markdown deck import and `./import-decks` | parsing an upstream format, license boundaries, sourcing research | done |
| M9 | generator, validation and inbox (schema v4) | async worker, untrusted output validation, human approval before scheduling | done |
| M10 | settings page, live config, remote OpenCode provider | runtime config swap, write-only secrets, two provider transports | done |
| M11 | lesson queue and `j/k` navigation | snapshot query, client cursor, key routing | done |
| M12 | durable generation jobs, cancellation, per-batch size | SQLite job queue, at-least-once retries, idle guard | done |

## Decisions

| Decision | Choice | Why |
|---|---|---|
| Transport | long-lived daemon over UDS | live updates, background refresh; more Rust surface to learn |
| Learning format | micro-lesson + retrieval question | retention needs retrieval; a wallpaper needs brevity |
| Content | curated corpus + feed links by default | no keys, no cost, offline-testable; generation is opt-in |
| Dynamic cards | recall for pills/imports, choice for generated | recall fits self-graded reading; generated cards keep the authored multiple-choice shape and go through the inbox |
| Feed pills | created on link open, due next day | "opened" is the strongest local signal that you read it; clear-on-open stays a separate action |
| Ready-made content | import public decks, don't scrape them | 600+ real cards now; C++ and freshness still need the generator |
| Generation | hosted OpenAI-compatible or OpenCode remote, inbox approval | best quality for C++/architecture; approval keeps a wrong fact out of the schedule |
| Reader navigation | `j/k` moves through a due/new snapshot; `h/l` moves the answer | one queue keeps browsing cheap; the answer still has a direct 1-4 path |
| Generation execution | durable SQLite batch queue | a closed popup or shell restart must not drop a batch |
| Batch size | `per_batch`, appends to the inbox | the user asked to queue more cards while pending ones exist |
| OpenCode transport | direct remote API, not the local client | the local CLI is an extra hop; the remote endpoint is the one the account actually calls |
| Packaging | build from source via `./install` | auditable; no downloaded executables at install time |
| v1 scope | learning first, news second | proven pipeline before the second source type |
| Desktop card | dashboard grid | user's choice; accepted the visual-noise tradeoff |
| Desktop surface host | `Loader` in `Service.qml`, not a `panel` kind | a panel kind makes the shell route summon/hide to it and stops reaching the bar popup |
| Plugin id | `io.github.juanpa0128j.dev-digest` | permanent identity; namespace is the user's |

## Non-goals for v1

- automatic scheduled generation (batches start on `g`; they continue in the background once started)
- multi-machine sync
- an in-app card editor (imports are supported; editing stays in the file/DB)
- a web UI
- background refresh while the shell is not running
