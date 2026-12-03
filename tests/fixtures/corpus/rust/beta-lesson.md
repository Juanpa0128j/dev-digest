---
id: rust.beta-lesson
track: rust
concept: Borrowing rules
source: https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html
snippet:
  lang: rust
  code: |
    let mut data = vec![1, 2, 3];
    let first = &data[0];
    data.push(4);
    println!("{}", first);
question:
  type: choice
  prompt: Which line does the compiler reject?
  options:
    - Reading the first element
    - Creating a shared reference
    - Pushing while first is borrowed
    - Printing the first element
  answer: 2
  explain: |
    A shared borrow keeps data readable, but pushing needs a mutable borrow.
    The two cannot coexist, so the push is rejected while first is alive.
---
Borrowing lets code read or modify a value without taking ownership. A shared reference, written with an ampersand, allows many readers at the same time. A mutable reference allows exactly one writer, and no readers may coexist with it.

The restriction exists to prevent data races at compile time. If two aliases could write to the same memory, a read could observe a half-updated value. Rust rejects that program before it runs.

References also carry a lifetime. The compiler proves that every borrow ends before the owner is moved or dropped. When the proof fails, the fix is usually to shorten the borrow, clone the value, or restructure the function.
