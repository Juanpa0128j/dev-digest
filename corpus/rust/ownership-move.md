---
id: rust.ownership-move
track: rust
concept: Move semantics
source: https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html
snippet:
  lang: rust
  code: |
    let s1 = String::from("hi");
    let s2 = s1;             // the handle moves into s2
    println!("{s1}");        // error: borrow of moved value
    let s3 = s2.clone();     // explicit deep copy
    println!("{s2} {s3}");   // both are valid
question:
  type: choice
  prompt: "What does the compiler do with the println that uses s1 after the move?"
  options:
    - "It prints hi, because assigning a String copies it"
    - "It rejects the use of s1, which was moved into s2"
    - "It prints an empty string, because s1 was cleared"
    - "It copies the heap buffer so both bindings stay valid"
  answer: 1
  explain: |
    Assigning a String moves the handle, so s2 owns the buffer and s1 is
    unusable; only an explicit clone keeps both bindings valid. Implicit copying
    on assignment is limited to types that implement Copy.
---
Every value in Rust has exactly one owner. When the owner goes out of scope the
value is dropped, and its heap memory is freed. That is how Rust manages memory
without a garbage collector.

Assigning a String does not copy its buffer. It moves the handle, the pointer,
length and capacity, so the new binding owns the buffer and the old name becomes
invalid. The compiler rejects any later use as a borrow of a moved value.
Allowing both names to stay usable would mean two drops of the same allocation.

Types such as integers, booleans and characters behave differently: they
implement Copy, so assignment duplicates the bits and both bindings stay
usable. For a String or a vector you can ask for the same effect with clone,
which allocates a fresh buffer. Because clone is visible in the source, the
cost is never a surprise.
