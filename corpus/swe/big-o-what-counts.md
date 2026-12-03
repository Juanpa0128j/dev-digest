---
id: swe.big-o-what-counts
track: swe
concept: Big-O counts growth
source: https://mitpress.mit.edu/9780262046305/introduction-to-algorithms/
snippet:
  lang: text
  code: |
    for each user in users:              # n iterations
        for each order in user.orders:   # m iterations each
            total += order.amount
    # cost grows as n * m, not n + m
question:
  type: choice
  prompt: An algorithm makes two passes over n items inside another pass over n items. What is its Big-O?
  options:
    - O(n), because there are only three loops
    - O(n squared), because the loops multiply
    - O(2n), because constants stay in the bound
    - O(log n), because the passes halve the work
  answer: 1
  explain: |
    The outer loop runs n times and each iteration does 2n work, so the product
    is 2n squared. Big-O drops the constant 2, leaving n squared.
---
Big-O describes how running time grows as the input size grows. It is not a stopwatch. An algorithm that makes three passes over n items is O(n), and one that makes two nested passes is O(n squared), because constants and lower-order terms disappear as n becomes large.

That is why a hash lookup and an array scan can both feel fast on a small list while scaling differently. A nested loop is not slow because of a bad compiler or a slow language; its cost is the product of the loop lengths. Doubling n quadruples the work.

When someone says an implementation is O(n log n), ask what n counts. Counting the wrong quantity, such as requests instead of bytes per request, produces a bound that says nothing useful. Growth rate compares shapes, not machines.
