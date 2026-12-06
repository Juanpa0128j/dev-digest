# Review guide

This is the short version of what the code does and where to look. The deeper
version is `docs/ARCHITECTURE.md`; the product plan and decisions are in
`docs/PLAN.md`.

## In one paragraph

An Omarchy shell plugin (`io.github.juanpa0128j.dev-digest`) with a QML front end and a Rust daemon.
The daemon owns SQLite, a 16-lesson authored corpus, SM-2 scheduling and an
11-feed news refresher. Cards also arrive at runtime: opening a headline creates
a recall card for tomorrow, and `--import` loads a CSV/TSV/Markdown deck. An
optional generator writes multiple-choice cards into an inbox; nothing is
scheduled until a human approves it. The QML side
owns the bar glyph, the popup reader, the news list and an optional wallpaper
dashboard. They speak NDJSON over a Unix socket that is created mode `0600`;
there is no TCP listener. Everything is local and keyless.

## Where to start

| File | Lines | Read it for |
|---|---|---|
| `README.md` | 170 | product, install, keys, data paths |
| `docs/PLAN.md` | ~205 | decisions, protocol, milestones |
| `src/dispatch.rs` | ~350 | the whole backend API in one match |
| `src/scheduler.rs` | 163 | SM-2, pure and easy to test |
| `src/store/` | ~1750 | schema, cards, recall, generation jobs, inbox, corpus, feeds, reminder |
| `src/deck.rs` | ~260 | `--import` parsing: JSON, CSV/TSV/Markdown, HTML flattening |
| `src/generate.rs` | ~460 | config, providers, prompt, validation, settings merge, worker |
| `src/generate/client.rs` | ~90 | the two transports |
| `src/store/generation.rs` | ~140 | durable job claim, finish, requeue, cancel |
| `src/store/inbox.rs` | ~150 | pending cards, approve, discard, generated-today counter |
| `src/news.rs` | 338 | sources, conditional GET, throttles |
| `Service.qml` | ~640 | socket lifecycle, reconnect, queue, generation status |
| `Panel.qml` | ~600 | reader state machine, queue cursor, four tabs, keys |
| `InboxView.qml` | ~350 | pending review, generate, cancel queued |
| `SettingsView.qml` | ~290 | provider form, batch size, write-only key |
| `Desktop.qml` | 234 | layer-shell dashboard, empty input mask |

Suggested route: `dispatch.rs` → `scheduler.rs` → `store/cards.rs` →
`Service.qml` → `Panel.qml`. News is a separate path and can be reviewed later.

## Invariants worth checking

1. **One writer, one lock.** Every store call locks a mutex for the duration of
   the call; no lock is held across an `await`. The socket handlers are async but
   touch the store only through `AppState` methods.
2. **Reviews are append-only.** `reviews` is never updated or deleted.
   `corpus.reload` may deactivate a card but never resets its schedule or history.
3. **The daemon is start-on-demand.** `Service.qml` connects first, spawns only
   after a failed connect, and treats a stale socket as dead.
4. **No input on the desktop.** `Desktop.qml` uses `mask: Region {}` and no input
   handlers; `exclusiveZone: 0` means it reserves no space.
5. **Text is never markup.** Lesson bodies, prompts, titles and summaries render
   with `Text.PlainText`. Links are opened only when the scheme is `https`.
6. **One reminder per local day.** `reminder.claim` writes the local date to
   `meta` before returning `claimed: true`; a second call that day returns false.
7. **The bar popup stays summonable.** The desktop surface is loaded by the
   service, not declared as a `panel` kind, because a plugin with both
   `bar-widget` and `panel` kinds is owned by the panel loader and
   `omarchy-shell shell toggle io.github.juanpa0128j.dev-digest` stops reaching the popup.
8. **Runtime cards survive a corpus reload.** `load_corpus` deactivates only
   `origin='authored'` and reads the previous set with the same filter, so feed
   pills and imported decks are neither deactivated nor counted as removed.
9. **A feed pill is a review, not new material.** It is inserted with `reps = 1`
   and due tomorrow, and every new-card query excludes `origin='feed'`, so opening
   headlines can never spend your `newPerDay` budget.
10. **Imported cards are new material.** They are inserted with `reps = 0`, enter
    the normal new-card queue, and are deduplicated by the hash of the prompt.
11. **Pending cards are invisible.** Generated cards have `pending = 1` and no
    schedule; every scheduler query filters `pending = 0`. Approval is the only
    path into the queue.
12. **Model output is untrusted.** Every generated field is cleaned, bounded and
    validated before it becomes a `Lesson`, rendered as plain text, and stored
    without a schedule.
13. **The key is write-only.** `settings.get` returns `has_key`, never the value;
    `settings.set` writes it once with mode 0600 and the reply is keyless. The
    form field is blank on every load.
14. **Secrets stay on https.** An OpenAI-compatible base URL must be `https`,
    unless the host is localhost. The OpenCode endpoint is fixed to the remote
    https URL.
15. **The reader queue is a snapshot.** `lesson.queue` orders due reviews, then
    new cards up to the allowance. `j/k` moves a client cursor; browsing does
    not spend the new-card allowance until a card is graded.
16. **Generation is durable and at-least-once.** Jobs live in SQLite;
    `running` rows are requeued on startup. Deterministic card ids plus
    `INSERT OR IGNORE` make retries idempotent, and cancellation only touches
    `queued` rows.
17. **Idle exit cannot kill a batch.** `src/server.rs` skips the idle timeout
    while any generation row is queued or running.

## Risk areas, highest first

| Area | What to look for |
|---|---|
| Socket permissions and lifecycle | `src/server.rs`: bind, `0600`, stale path, idle exit, one instance |
| Protocol parsing | `src/protocol.rs`, `src/dispatch.rs`: 1 MiB cap, bad line never kills the connection, ids |
| SQL and migrations | `src/store/schema.rs`, `src/store.rs`: `user_version`, WAL, deactivation vs. deletion |
| Feed fetching | `src/news.rs`: 5 MiB cap, 4 concurrent, conditional GET, no unbounded growth |
| QML key routing | `Panel.qml` + `Ui/PanelKeyCatcher`: `Tab`, `Esc`, digits, `j/k` lesson, `h/l` answer, `c` cancel; focus follows `open` |
| Panel sizing | `Panel.qml`: content lives in a `Component` scope, so `viewHeight` is read via `loadedContent` |
| Layer shell | `Desktop.qml`: `WlrLayer.Bottom`, empty `Region`, `exclusiveZone: 0`, one window per output |
| Reminder | `src/store/reminder.rs`, `Service.qml`: local-day boundary, no duplicate on restart |
| Import parsing | `src/deck.rs`: quote handling, HTML stripping, Markdown blocks, empty rows, dedupe by prompt |
| Origin isolation | `src/store/corpus.rs`, `src/store/cards.rs`: reload scope, new-card queries |
| Generation | `src/generate.rs`: response extraction, field validation, dedupe; key never logged |
| Generation queue | `src/store/generation.rs`, `src/state.rs`, `src/generate.rs`: claim/requeue, queued vs. running cancel, idle guard, at-least-once retries |
| Inbox | `src/store/inbox.rs`: approve creates the schedule, discard is permanent, cancellation only affects queued batches |
| Settings | `src/state.rs`, `src/generate.rs`: live swap, atomic 0600 write, key never echoed |

## Run it

```bash
./dev check                 # fmt --check, clippy -D warnings, tests, manifest validate
./dev test                  # 144 tests
omarchy plugin validate .
```

Protocol smoke test without the shell:

```bash
printf '%s\n' '{"v":1,"id":1,"method":"state.get","params":{"new_per_day":3}}' \
  | devdigest-core --stdio --db /tmp/dd.db --corpus ./corpus
```

For the UI, install and restart: `./install --enable --restart`. The bar glyph
opens the popup; `Tab` switches to news.

## What is not covered by tests

- Layer-shell placement and the empty input mask (checked by hand: clicks pass
  through, windows cover the tiles).
- QML focus and key routing (checked by hand: `j/k` changes the queue
  position, `Tab` reaches the inbox, `c` reports cancellation).
- The notification click action (the argv was verified directly; the toast has
  not been clicked).
- The recall reader (no options, `Enter` reveals, `ANSWER` block) was checked by
  hand in the running shell.
- The inbox tab, its pending badge and the generate → approve flow were verified
  over the protocol with a mock OpenAI-compatible endpoint. A populated inbox
  screenshot is in `docs/images/inbox.png`.
- Durable generation was verified with a slow mock provider: three batches, one
  running, two queued, `generate.cancel` cancelled two, and the running batch
  still inserted its card after the idle timeout.
- Visual output after a theme change.

## Known limitations

- The corpus is 16 lessons: enough to prove the engine, not a curriculum.
- A feed pill's answer is the feed summary. It is a memory jog, not a graded
  explanation, and feeds with empty summaries produce no card.
- Imports dedupe by prompt, so updating an answer under the same prompt is
  ignored unless the old card is deleted first.
- `.apkg` (Anki's binary package) is not supported; export to CSV/TSV or JSON.
- The Markdown importer assumes the Coding-Flashcards shape. A deck that uses
  `---` inside a card would split early; none of the upstream cards do.
- Imported cards are personal-use only where the upstream deck says so; the
  repository ships the fetcher, not the content.
- Generation is on demand only (`g`), not scheduled. Batches continue in the
  background once started, but nothing starts one automatically.
- The client speaks the OpenAI chat-completions shape. Anthropic and Gemini
  native APIs are not implemented; use an OpenAI-compatible gateway.
- One fixed schedule and no settings for the news window (7 days) or retention
  (30 days); they are constants with tests.
- `newPerDay` can be raised to 50 but the corpus is smaller than that.
- No sync, no export, no user-authored cards. See "Non-goals" in `docs/PLAN.md`.

## Open questions

- Is `LessonView.qml` (397 lines) too much UI in one file, or is the phase split
  enough?
- Should the dashboard's five-minute headline refresh also run while the popup is
  open, or is the popup's own load authoritative?
- Is SQLite the right store for a single-user desktop plugin, or would JSON files
  be simpler to inspect?
