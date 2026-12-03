---
id: rust.lifetimes-returning-references
track: rust
concept: Lifetime on a return
source: https://doc.rust-lang.org/book/ch10-03-lifetime-syntax.html
snippet:
  lang: rust
  code: |
    fn longest<'a>(x: &'a str, y: &'a str) -> &'a str {
        if x.len() > y.len() { x } else { y }
    }
question:
  type: choice
  prompt: "Why does this function need a named lifetime when it takes two slices and returns one?"
  options:
    - "Because the returned slice must be copied before it is returned"
    - "Because the compiler cannot tell which argument the result borrows from"
    - "Because a string slice cannot outlive the function call"
    - "Because two input references may not share the same lifetime"
  answer: 1
  explain: |
    Elision gives the single input lifetime to the output, but with two inputs
    there is no unique choice, so the compiler cannot know how long the result is
    valid. Naming one lifetime on both inputs and the output says the result
    lives no longer than both.
---
A reference is only valid while the value it points to is alive, and the
compiler proves that for every borrow. When a function returns a reference, the
compiler must know which argument it borrows from, because that decides how
long the caller may keep using the result.

Elision handles the common shapes. Each input reference gets its own lifetime;
if there is exactly one input lifetime, it is also given to the output; if a
method takes self by reference, that lifetime goes to the output. With two input
references and one returned reference none of those rules apply, so the
programmer names a lifetime and states that the output is valid for no longer
than both inputs.

The annotation does not extend anything. It only states a relationship that the
compiler then enforces at every call site.
