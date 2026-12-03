---
id: swe.gamma-lesson
track: swe
concept: Cache invalidation
source: https://aws.amazon.com/builders-library/caching-challenges-and-strategies/
snippet:
  lang: text
  code: |
    value = cache.get(key)
    if value is missing:
        value = db.read(key)
        cache.set(key, value, ttl=60)
question:
  type: choice
  prompt: A write updates the database but its cache delete fails. What happens next?
  options:
    - The cache serves the old value until expiry
    - The database rolls back the write
    - The next read misses and repairs itself
    - The cache re-reads the database
  answer: 0
  explain: |
    The delete never reached the cache, so the stale entry stays until a TTL
    expiry or another invalidation.
---
Cache-aside reads the cache first and falls back to the database on a miss. A
write updates the database and then invalidates the cached entry. The gap between
those two steps is where stale data lives.

A time to live bounds staleness without any coordination: the entry expires after
a fixed interval and the next read refills it. Explicit invalidation reacts
sooner, but it depends on every writer remembering to call it.

Combining both is common. The write path invalidates immediately, and the TTL
acts as a safety net for a missed call or a failed delete.
