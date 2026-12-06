# Where lesson cards come from

The question this document answers: is there a feed of ready-made engineering
cards, so the plugin can grow without authored lessons and without an LLM?

Short answer: **no single feed, and no source that covers all six topics.** There
are deck repositories and quiz sites. They are useful for volume, but they do not
update often enough to be the "dynamic" path, and their licenses differ.

## What exists

| Source | Covers | Volume | Format | License | Last update |
|---|---|---|---|---|---|
| [ad-si/Coding-Flashcards](https://github.com/ad-si/Coding-Flashcards) | Rust, C | 557 Rust, 46 C (counted from `cards.md`) | Markdown: `---` between cards, `. . .` between question and answer | MIT for Rust; the C directory has no license file | May 2026 |
| [tomaszs/*-flashcards-free](https://github.com/tomaszs) (53 decks) | agents, LLM, system design, many SWE topics | 100 per deck | `.apkg` only; `deck-source/topics.md` is not the cards | "Personal Study License", all rights reserved | Sep 2026 |
| [daneb/ai-system-design-primer](https://github.com/daneb/ai-system-design-primer) | AI/LLM system design | one deck | TSV export + `.apkg` | CC BY 4.0 | Dec 2026 |
| [donnemartin/system-design-primer](https://github.com/donnemartin/system-design-primer) | system design | large | `.apkg` | NOASSERTION (check `LICENSE.txt`) | Sep 2026 |
| [cppquiz.org](https://cppquiz.org) | C++ | 189 questions | HTML; **no API or feed found** | CC BY-SA 4.0 | ongoing |
| [dtolnay/rust-quiz](https://github.com/dtolnay/rust-quiz) | Rust | 35 questions | Markdown | CC BY-SA 4.0 | rare |

Notes from checking the sources directly:

- `cppquiz.org` has no working feed at `/feed`, `/rss`, `/atom`, `/quiz/feed` or
  `/quiz/rss` (all `404`). Its questions are server-rendered pages.
- Most search results for "architecture flashcards" are about **buildings**. The
  software topic is published as "system design".
- The Coding-Flashcards Rust file contains one corrupted closing fence
  (```` ```gration_test.rs ````). The importer splits on `---` instead of tracking
  fences, so that card still lands correctly.

## What the plugin supports today

`devdigest-core --import` reads:

| Extension | Shape |
|---|---|
| `.md` | Coding-Flashcards Markdown |
| `.csv` / `.tsv` | `prompt, answer[, source]`, optional header |
| `.json` | `{"deck": "...", "cards": [{"prompt", "answer"}]}` or a bare array |

Imports are deduplicated by the hash of the prompt, so re-running is safe.
`./import-decks` fetches the Rust and C decks and imports both.

`.apkg` is not supported. It needs zip + zstd + SQLite parsing, and the decks
that matter are personal-use only, so it would be a "bring your own deck"
feature: the fetcher can live here, the cards cannot.

## Licensing rules for this repository

- Ship the **fetcher**, never the fetched cards.
- MIT (Coding-Flashcards Rust): fine with attribution.
- No license (Coding-Flashcards C) and the personal-use decks: local use only.
- CC BY-SA (cppquiz, rust-quiz): attribution, and any redistributed derivative
  must stay share-alike.
- CC BY (ai-system-design-primer): attribution.

## Why the generator is still needed

The decks solve *volume once*. They do not solve:

- **C++ at depth** without scraping cppquiz.
- **Freshness**: the two good sources last changed in May and September.
- **Agents and architecture** beyond interview-prep decks.

That is why the plan is decks first, then the hosted generator (OpenAI-compatible
or OpenCode remote) with an inbox for review. Generated cards are the only path that produces new material on a
schedule across all six topics.
