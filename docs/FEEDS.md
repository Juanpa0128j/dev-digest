# News feeds

The news half of Dev Digest: fixed HTTPS sources, keyless, fetched by the core
and rendered as headline + source + age. No LLM, no summarization, no scraping
of arbitrary URLs.

## Sources

`kind` is the parser (`rss`, `atom`, `hn`, `cisa`). `every` is the source's own poll
interval; the refresher wakes every 15 minutes and fetches only what is due.

| id | kind | url | every | weight |
|---|---|---|---|---|
| `hn` | hn | `https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=30` | 15m | 1.10 |
| `lobsters` | rss | `https://lobste.rs/rss` | 15m | 1.05 |
| `cisa` | cisa | `https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json` | 6h | 1.25 |
| `krebs` | rss | `https://krebsonsecurity.com/feed/` | 15m | 1.20 |
| `therecord` | rss | `https://therecord.media/feed` | 15m | 1.20 |
| `bleeping` | rss | `https://www.bleepingcomputer.com/feed/` | 15m | 1.15 |
| `lwn` | rss | `https://lwn.net/headlines/rss` | 60m | 1.05 |
| `rust` | atom | `https://blog.rust-lang.org/feed.xml` | 60m | 1.00 |
| `simon` | atom | `https://simonwillison.net/atom/everything/` | 60m | 1.00 |
| `hf` | rss | `https://huggingface.co/blog/feed.xml` | 60m | 1.00 |
| `arxiv` | atom | `https://export.arxiv.org/api/query?search_query=cat:cs.AI&sortBy=submittedDate&sortOrder=descending&max_results=25` | 60m | 1.00 |

Verified 2026-12-03: all eleven answer 200. CISA, Rust and Lobsters send
ETag/Last-Modified; the rest are small enough that conditional GET is a bonus,
not a requirement.

## Fetch rules

- `reqwest` with rustls, HTTP/2, gzip and brotli. User agent
  `devdigest/0.1 (+https://github.com/Juanpa0128j/dev-digest)`.
- Timeout 15s. Response body cap 5 MiB; CISA is ~1.9 MiB and is the largest.
- Conditional GET: store `etag` and `last_modified` per source; send
  `If-None-Match` / `If-Modified-Since`; 304 is a success with zero items.
- At most 4 fetches in flight (tokio `JoinSet` with a semaphore or chunks).
- A failed source keeps its previous items and records `last_error`; it never
  deletes or blanks another source's data.
- Cap what one fetch can inject: newest 30 items per source, newest 100 stored
  per source.
- Retention: drop items older than 30 days, and never keep more than 1000 rows.

## Normalization

- `title`: trimmed, plain text, max 200 chars.
- `url`: canonicalised with the `url` crate: lowercase scheme and host, drop the
  fragment, drop `utm_*`, `ref`, `source`, `fbclid`, `gclid`, sort the remaining
  query pairs. Items without an `https` URL are dropped.
- `summary`: HTML tags stripped, entities decoded, whitespace collapsed, 280
  chars max on a char boundary.
- `published_at_ms`: feed timestamp; if absent, `fetched_at_ms`. Never future
  by more than one day (clamp).
- `id`: SHA-256 of the canonical URL, hex. Re-fetching the same story updates
  the row instead of duplicating it.

## Source adapters

- **rss / atom**: `feed-rs`, first 30 entries. `link` from the entry's alternate
  link, `published` from `published` then `updated`.
- **hn**: Algolia `hits[]`; `title`, `url` (fallback to the HN item page),
  `created_at_i` seconds, summary `"<points> points · <num_comments> comments"`.
- **cisa**: `vulnerabilities[]` sorted by `dateAdded` descending, newest 25.
  Title `"<cveID>: <vulnerabilityName>"`, summary `"<vendorProject> <product>:
  <shortDescription>"`, URL `https://nvd.nist.gov/vuln/detail/<cveID>`.

## Ranking and unread

- Panel order: `published_at_ms DESC`, then `weight DESC`, then `id`.
- `state.get.unread` = items with `seen_at_ms IS NULL` published in the last 7
  days.
- `feed.list {limit, mark_seen}` returns the newest `limit` items (default 30,
  max 100) plus `unread` counted **before** marking. `mark_seen: true` sets
  `seen_at_ms = now` on every currently unseen item. The panel calls it once on
  open, which is the agreed "clear on panel open" model.
- `feed.refresh` asks the refresher to run now; it returns `{accepted: true}`
  rather than blocking on the network.

## Protocol

```json
{"v":1,"id":7,"method":"feed.list","params":{"limit":30,"mark_seen":true}}
{"id":7,"ok":true,"result":{"items":[{"id":"…","source":"cisa","title":"…","url":"https://…","summary":"…","published_at_ms":1764740000000,"age_sec":42,"weight":1.25}],"unread":12}}

{"v":1,"id":8,"method":"feed.refresh","params":{}}
{"id":8,"ok":true,"result":{"accepted":true}}
```

## UI contract

- Second tab in the same panel: `LESSONS` / `NEWS`, switched with `Tab`.
- Rows: title (wrapped, two lines max), source label, age (`3m`, `2h`, `4d`).
- `Enter` opens the URL with `Qt.openUrlExternally`; only `https` URLs.
- `r` calls `feed.refresh` and shows `refreshing…` until the next list arrives.
- Bar tooltip: `N due · M new`. The due dot stays tied to lessons.
- All feed text is `Text.PlainText`; a headline is untrusted input.
