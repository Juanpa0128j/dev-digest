# Lesson corpus format

One Markdown file per lesson: YAML frontmatter, then a plain-text body.
Files live at `corpus/<track>/<slug>.md`.

The body is **plain text, not Markdown**. The panel renders it with
`Text { textFormat: Text.PlainText }`; rich text from a file is a markup
injection sink, and there is no reason for a lesson body to carry formatting.
Paragraphs are separated by one blank line.

## Schema

```markdown
---
id: rust.ownership-move
track: rust
concept: Move, not copy
source: https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html
snippet:
  lang: rust
  code: |
    let s1 = String::from("hi");
    let s2 = s1;
    println!("{}", s1);
question:
  type: choice
  prompt: What does the compiler do with the last line?
  options:
    - Prints "hi" twice
    - Fails: s1 was moved into s2
    - Fails: String cannot be printed
    - Copies the string onto the stack
  answer: 1
  explain: |
    Assigning a String moves ownership. s1 is unusable afterwards, so the
    println! is a use-after-move error. Copying would require a Copy type.
---
Ownership is what lets Rust free memory without a garbage collector. Each value
has exactly one owner, and the owner is responsible for dropping it.

Assigning a String does not copy its heap buffer. It moves the handle: the new
binding owns the buffer, and the old binding becomes invalid. The compiler
rejects any later use of the old name.

Types that are cheap to duplicate, such as integers, implement Copy instead.
For those, assignment copies and both names stay valid.
```

## Field rules

| Field | Rule |
|---|---|
| `id` | `track.slug`, lowercase, unique across the corpus |
| `track` | `rust` or `swe` |
| `concept` | 1–6 words, shown as the card title |
| `source` | `https://` URL to the primary reference |
| `snippet.lang` | `rust`, `c`, `cpp`, `python`, `sql`, `text`, or `bash` |
| `snippet.code` | ≤ 20 lines, ≤ 800 chars; the smallest code that shows the point |
| `question.type` | `choice` |
| `question.prompt` | one sentence, ≤ 160 chars |
| `question.options` | exactly 4, each ≤ 90 chars |
| `question.answer` | 0-based index into `options` |
| `question.explain` | 1–3 sentences; say why the right answer is right |
| body | 60–180 words, 2–4 paragraphs, plain text |

## Writing rules

- Teach one idea. If the body needs "also", it is two lessons.
- The question must test the idea, not recall of the wording. A reader who
  understood the body should be able to answer; a reader who skimmed should not.
- Distractors must be plausible mistakes, not obviously wrong filler.
- Do not put Markdown, HTML, backticks, bullets or headings in the body.
- Avoid dates, versions that will age, and "recently" claims. Prefer durable facts.
- Never invent a URL. If unsure of the canonical source, use the language or
  project's official documentation root.

## Example: a concept with no code

```markdown
---
id: swe.idempotency
track: swe
concept: Idempotency
source: https://datatracker.ietf.org/doc/html/rfc9110#section-9.2.2
snippet:
  lang: text
  code: |
    retry(POST /payments, idempotency_key="abc123")
    retry(POST /payments, idempotency_key="abc123")  # same charge
question:
  type: choice
  prompt: What makes a retried payment request safe?
  options:
    - The client retries only on timeout
    - The server stores the idempotency key with the result
    - The request uses POST instead of GET
    - The client generates a new key per retry
  answer: 1
  explain: |
    The server must remember the key and replay the original result. A new key
    per retry creates a second charge, which is exactly what the key prevents.
---
An operation is idempotent when applying it twice has the same effect as
applying it once. GET and PUT are defined that way; POST is not.

Networks fail after the work is done but before the response arrives, so the
client cannot tell "did not run" from "ran and the reply was lost". Retrying a
non-idempotent POST can charge a card twice.

The standard fix is a client-generated key sent with the request. The server
records the key and the outcome, and a repeat with the same key returns the
stored outcome instead of performing the work again.
```

## Beyond this folder

`corpus/` is the *authored* spine. Two other origins share the same reader and
scheduler and are not stored here:

- **Feed pills** — created when a headline is opened in the news tab. The prompt
  is fixed; the answer is the feed summary.
- **Imported decks** — `devdigest-core --import deck.csv|deck.json`. See the
  README for the file shapes.

Both are `question.type: recall`: no options, and the answer is revealed before
grading. They live only in SQLite, and `corpus.reload` never deactivates them.

Public deck repositories can be imported without touching this folder:
`devdigest-core --import rust.md` understands the Coding-Flashcards Markdown
shape, and `./import-decks` fetches the Rust and C decks. See `docs/SOURCES.md`.
