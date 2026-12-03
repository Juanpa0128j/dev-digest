---
id: rust.send-sync
track: rust
concept: Send and Sync
source: https://doc.rust-lang.org/book/ch16-04-extensible-concurrency-sync-and-send.html
snippet:
  lang: rust
  code: |
    use std::sync::{Arc, Mutex};

    let count = Arc::new(Mutex::new(0));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let shared = Arc::clone(&count);
        handles.push(std::thread::spawn(move || {
            *shared.lock().unwrap() += 1;
        }));
    }
question:
  type: choice
  prompt: "Why is Rc rejected where Arc is accepted for sharing a Mutex across threads?"
  options:
    - "Rc updates its count non-atomically, so concurrent clones could corrupt it"
    - "Rc cannot be cloned, so there is nothing to move into the closure"
    - "Mutex requires its contents to implement Copy before it can be shared"
    - "Arc copies the guarded value into each thread, while Rc shares it"
  answer: 0
  explain: |
    Rc is neither Send nor Sync because its reference count is a plain integer
    that two threads could update at once. Arc uses atomic operations and is Send
    and Sync when its contents are.
---
Send says that a value can be moved to another thread; Sync says that a shared
reference to it can be used from several threads. Both are marker traits with no
methods, and both are derived automatically: a struct is Send or Sync when all of
its fields are.

Rc is neither, because its reference count is a plain integer. Two threads
cloning or dropping the same allocation would update that count without
synchronization, so the type is confined to one thread. Arc pays for atomic
operations and is Send and Sync whenever its contents are.

Sharing mutable state usually means an Arc around a Mutex. The Arc is cloned into
each thread to share ownership, and the Mutex lets one thread at a time reach the
value inside; locking returns a guard that unlocks when it is dropped. A Mutex is
Sync only when its contents are Send, which is exactly the guarantee needed to
move the guarded value between threads safely.
