---
id: swe.hash-map-vs-tree
track: swe
concept: Hash map or tree
source: https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/util/TreeMap.html
snippet:
  lang: text
  code: |
    hash map:  get(key)              average O(1), unordered
    tree:      get(key)              O(log n), keys sorted
    tree:      first_key_above(k)    O(log n)
    hash map:  first_key_above(k)    O(n) scan plus sort
question:
  type: choice
  prompt: A service needs the lowest account balance above a threshold under a hard latency budget. Which structure fits?
  options:
    - A hash map, because average lookup is O(1)
    - A balanced tree, because ordered range queries are O(log n)
    - A hash map, because iteration follows insertion order
    - A tree, because it guarantees O(1) worst-case lookup
  answer: 1
  explain: |
    Finding the next key above a threshold is a range query, which a balanced
    tree supports in O(log n) while keeping keys ordered. A hash map has no key
    order, so that query needs a scan.
---
Both structures map keys to values, but they make different promises. A hash map computes a bucket from the key, so lookup is O(1) on average and iteration order is unrelated to key order. A balanced search tree keeps keys sorted, so lookup is O(log n) and ordered traversal or a range query is natural.

The word average matters. If many keys collide, hash map operations degrade toward O(n), and an attacker who can choose keys can force that deliberately. A balanced tree keeps its O(log n) guarantee in the worst case, which is why latency-sensitive systems sometimes pay the extra comparison cost.

Choose the hash map when you need point lookups and do not care about order. Choose the tree when you need the smallest key above a threshold, a sorted scan, or a bounded worst case.
