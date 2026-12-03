---
id: swe.retries-and-backoff
track: swe
concept: Retries need backoff
source: https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/
snippet:
  lang: text
  code: |
    attempt = 0
    while attempt < 5:
        if call():
            return success
        delay = min(cap, base * 2 ** attempt)
        sleep(random(0, delay))
        attempt += 1
    return failure
question:
  type: choice
  prompt: Why add random jitter to exponential backoff between retries?
  options:
    - It reduces the total number of retries a client needs
    - It prevents clients from retrying in synchronized waves
    - It makes non-idempotent requests safe to repeat
    - It removes the need for a maximum attempt count
  answer: 1
  explain: |
    Without jitter, clients that fail together wait the same delay and retry
    together, so the load arrives in bursts that can keep a struggling service
    down. Jitter spreads those attempts out.
---
A retry is a bet that the failure was transient. Without a limit, it is a bet placed forever. Every retry policy needs a maximum attempt count, a deadline, and a decision about which errors qualify; retrying a validation error only wastes capacity.

Backoff spaces attempts apart so a struggling dependency can recover. Exponential backoff doubles the delay each time, and jitter randomizes it. Without jitter, clients that failed together retry together, producing synchronized waves that keep the service down. That pattern is a retry storm, and it turns a brief blip into an outage.

Retries also multiply load: three layers each making three attempts can send twenty-seven requests for one user action. Retry only operations that are safe to repeat, and prefer retrying at one layer.
