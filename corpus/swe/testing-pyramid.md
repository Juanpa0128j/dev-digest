---
id: swe.testing-pyramid
track: swe
concept: Testing pyramid
source: https://martinfowler.com/articles/practical-test-pyramid.html
snippet:
  lang: text
  code: |
    many   unit tests         fast, isolated, precise failure
    some   integration tests  real database, real HTTP
    few    end-to-end tests   full stack, highest confidence
    rule: push detail down; keep end-to-end for critical paths
question:
  type: choice
  prompt: An end-to-end suite fails randomly about once per run, so engineers rerun until green. What is the main cost?
  options:
    - End-to-end tests run too quickly to catch real bugs
    - Repeated failures train the team to ignore genuine regressions
    - Unit tests become slower because they share the environment
    - The pyramid requires deleting all end-to-end tests
  answer: 1
  explain: |
    When a red build usually means rerun, a real regression looks like more
    noise. The suite stops being a signal, and defects reach users.
---
The test pyramid is a shape, not a rule: many fast unit tests, fewer integration tests, and a small number of end-to-end tests. Unit tests exercise one function or class with dependencies replaced, so they localize a failure precisely and run in milliseconds. Integration tests check that real pieces fit together, such as a query against a real database. End-to-end tests drive the whole system the way a user does.

Each level catches what the others miss. Units catch logic errors but cannot prove the wiring works. Integration tests catch schema and contract mismatches. End-to-end tests catch broken deployment, routing, and authentication flows, which no unit test can see.

Their cost rises with scope, and so does flakiness. A test that fails for timing or environment reasons teaches the team to rerun it, and once rerunning is normal, real failures get ignored. A small, reliable end-to-end suite is worth more than a large, noisy one.
