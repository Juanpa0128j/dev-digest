---
id: swe.consistency-models
track: swe
concept: Consistency models
source: https://jepsen.io/consistency
snippet:
  lang: text
  code: |
    write(x = 2)   -> replica A
    read() from A  -> 2    read-your-writes
    read() from B  -> 1    eventual, converges later
    during a partition:
        refuse the read, or serve a possibly stale value
question:
  type: choice
  prompt: What does the CAP theorem actually constrain?
  options:
    - A system must permanently give up one of consistency, availability, or partition tolerance
    - During a network partition, a system must choose consistency or availability
    - Partition tolerance can be dropped to keep both consistency and availability
    - Eventual consistency becomes impossible once a partition occurs
  answer: 1
  explain: |
    CAP is about behavior while the network is split: a system can refuse some
    requests to stay consistent, or answer them and risk staleness. Without a
    partition it can offer both.
---
Strong consistency means a read sees the latest completed write. Eventual consistency means replicas converge over time, so a read may return an older value. Eventual is not a synonym for broken; it is a promise about convergence, and the length of the window matters.

Read-your-writes is a weaker, user-facing guarantee: after you write, your own reads see your write, even if other users briefly see the old value. Systems often get this by routing a user's reads to the replica that handled the write, or by waiting for a version token.

CAP is widely misread as pick two of three. The theorem is narrower: when a network partition occurs, a system must choose between answering consistently and staying available. With no partition, a system can offer both. The real design question is what it does while the network is split.
