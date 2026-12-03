---
id: rust.borrowing-rules
track: rust
concept: One mutable borrow
source: https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html
snippet:
  lang: rust
  code: |
    let mut v = vec![1, 2, 3];
    let first = &v[0];
    v.push(4);            // error: v is already borrowed
    println!("{first}");  // the borrow is still live here
question:
  type: choice
  prompt: "Why does the compiler reject the push while first is still used later?"
  options:
    - "Because push can only be called on an owned vector"
    - "Because a shared reference is live, so v cannot be borrowed mutably"
    - "Because push copies the whole vector and invalidates indexes"
    - "Because indexing a vector always takes ownership of the element"
  answer: 1
  explain: |
    A shared borrow and a mutable borrow cannot overlap, and first is still alive
    at the push because it is used afterwards. The same rule stops a reallocation
    from leaving that reference pointing at freed memory.
---
A reference lets a function use a value without taking ownership. Rust allows
any number of shared references to a value, or exactly one mutable reference,
but never both at the same time, and a reference must never outlive the value
it points to.

That rule removes data races at compile time. A data race needs two threads
touching the same memory with at least one write, and the aliasing rule already
forbids a writer while any reader exists. The rule also catches iterator
invalidation: pushing to a vector can reallocate its buffer, so a shared
reference to an element held across the push would point at freed memory. The
compiler refuses the push while that reference is still used.

Borrows end at their last use rather than at the end of the scope, so a value
can be borrowed again afterwards. The check is local and costs nothing at run
time.
