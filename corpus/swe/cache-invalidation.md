---
id: swe.cache-invalidation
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
    return value

    on write:
        db.write(key, new_value)
        cache.delete(key)
question:
  type: choice
  prompt: A write updates the database but its cache delete fails. What happens next?
  options:
    - The cache returns the old value until expiry or a later invalidation
    - The database rolls back the write automatically
    - The next read misses the cache and repairs itself
    - The cache serves the new value because it re-reads the database
  answer: 0
  explain: |
    The delete never reached the cache, so the stale entry stays and is served
    on the next read. Only a TTL expiry or another invalidation removes it.
---
Cache-aside is the common default: the application reads the cache, and on a miss reads the database, then fills the cache. Writes usually update the database and then invalidate or update the cached entry. The gap between those two steps is where stale data lives.

TTL is simple and self-healing: an entry expires after a fixed time, so staleness is bounded. Explicit invalidation reacts sooner but depends on every writer remembering to do it, and a missed call leaves the old value until the next expiry. Combining both is common: invalidate on write, keep a TTL as a safety net.

How stale is acceptable is a product question. A price shown one minute late may be fine; an account balance used for a transfer is not. Decide the tolerance per data type before choosing the mechanism.
