---
id: rust.alpha-lesson
track: rust
concept: Move, not copy
source: https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html
snippet:
  lang: rust
  code: |
    let s1 = String::from("hi");
    let s2 = s1;
    println!("{}", s1);
question:
  type: choice
  prompt: What does the compiler do with the last line?
  options:
    - Prints "hi" twice
    - Fails: s1 was moved into s2
    - Fails: String cannot be printed
    - Copies the string onto the stack
  answer: 1
  explain: |
    Assigning a String moves ownership. s1 is unusable afterwards, so the
    println! is a use-after-move error. Copying would require a Copy type.
---
Ownership is the rule that lets Rust free memory without a garbage collector. Every value has exactly one owner, and the owner drops the value when it goes out of scope.

Assigning a String does not copy its heap buffer. It moves the handle instead. The new binding owns the buffer, and the old binding becomes invalid, so the compiler rejects any later read of the old name.

Types such as integers implement Copy, which duplicates the value and keeps both bindings valid. For heap-backed types, cloning must be requested explicitly because a silent deep copy would be expensive.
