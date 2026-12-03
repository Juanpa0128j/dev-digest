---
id: swe.database-indexes
track: swe
concept: Indexes trade writes
source: https://www.postgresql.org/docs/current/indexes.html
snippet:
  lang: sql
  code: |
    CREATE INDEX users_email_idx ON users (email);

    SELECT * FROM users WHERE email = 'a@example.com';  -- index seek
    SELECT * FROM users WHERE email LIKE 'ada%';        -- index range
    SELECT * FROM users WHERE email LIKE '%ada%';       -- sequential scan
question:
  type: choice
  prompt: Why does a normal B-tree index fail to speed up a LIKE '%ada%' filter?
  options:
    - The pattern is case sensitive, which disables the index
    - There is no known prefix, so the tree cannot seek to a start point
    - B-trees index only numeric columns
    - The wildcard forces the planner to use the primary key instead
  answer: 1
  explain: |
    A B-tree finds a range by seeking to a known key prefix and scanning
    forward. A leading wildcard supplies no prefix, so every row must be tested.
---
An index is a second data structure that points into the table. A B-tree keeps keys sorted, so a lookup can descend in O(log n) instead of scanning every row. The table pays for that: each insert, update, or delete must also maintain the index, and the index occupies disk and memory.

An index helps most when it is selective, meaning the filter matches a small fraction of rows. An index on a boolean column that is true for half the table rarely beats a scan, because the planner still has to visit most pages. Composite indexes are ordered, so a query can use a leading column efficiently but not a trailing one on its own.

Pattern matching shows the same limit. A B-tree can seek to a known prefix, so a query for names starting with Ada can use the index. A leading wildcard gives no prefix to seek, so the database must read and test every row.
