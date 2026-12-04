# Review guide

This is the short version of what the code does and where to look. The deeper
version is `docs/ARCHITECTURE.md`; the product plan and decisions are in
`docs/PLAN.md`.

## In one paragraph

An Omarchy shell plugin (`jp.devdigest`) with a QML front end and a Rust daemon.
The daemon owns SQLite, a 16-lesson corpus, SM-2 scheduling and an 11-feed news
refresher. The QML side owns the bar glyph, the popup reader, the news list and
an optional wallpaper dashboard. They speak NDJSON over a Unix socket that is
created mode `0600`; there is no TCP listener. Everything is local and keyless.

## Where to start

| File | Lines | Read it for |
|---|---|---|
| `README.md` | 170 | product, install, keys, data paths |
| `docs/PLAN.md` | ~205 | decisions, protocol, milestones |
| `src/dispatch.rs` | ~350 | the whole backend API in one match |
| `src/scheduler.rs` | 163 | SM-2, pure and easy to test |
| `src/store/` | ~1200 | schema, cards, corpus, feeds, reminder |
| `src/news.rs` | 338 | sources, conditional GET, throttles |
| `Service.qml` | ~450 | socket lifecycle, reconnect, settings push |
| `Panel.qml` | ~390 | reader state machine, tabs, keys |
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
   `omarchy-shell shell toggle jp.devdigest` stops reaching the popup.

## Risk areas, highest first

| Area | What to look for |
|---|---|
| Socket permissions and lifecycle | `src/server.rs`: bind, `0600`, stale path, idle exit, one instance |
| Protocol parsing | `src/protocol.rs`, `src/dispatch.rs`: 1 MiB cap, bad line never kills the connection, ids |
| SQL and migrations | `src/store/schema.rs`, `src/store.rs`: `user_version`, WAL, deactivation vs. deletion |
| Feed fetching | `src/news.rs`: 5 MiB cap, 4 concurrent, conditional GET, no unbounded growth |
| QML key routing | `Panel.qml` + `Ui/PanelKeyCatcher`: `Tab`, `Esc`, digits, `r`; focus follows `open` |
| Panel sizing | `Panel.qml`: content lives in a `Component` scope, so `viewHeight` is read via `loadedContent` |
| Layer shell | `Desktop.qml`: `WlrLayer.Bottom`, empty `Region`, `exclusiveZone: 0`, one window per output |
| Reminder | `src/store/reminder.rs`, `Service.qml`: local-day boundary, no duplicate on restart |

## Run it

```bash
./dev check                 # fmt --check, clippy -D warnings, tests, manifest validate
./dev test                  # 92 tests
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
- QML focus and key routing (checked by hand through the reader and news tabs).
- The notification click action (the argv was verified directly; the toast has
  not been clicked).
- Visual output after a theme change.

## Known limitations

- The corpus is 16 lessons: enough to prove the engine, not a curriculum.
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
