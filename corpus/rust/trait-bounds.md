---
id: rust.trait-bounds
track: rust
concept: Trait bounds and dispatch
source: https://doc.rust-lang.org/book/ch10-02-traits.html
snippet:
  lang: rust
  code: |
    fn largest<T: PartialOrd>(items: &[T]) -> &T {
        let mut max = &items[0];
        for item in &items[1..] {
            if item > max {
                max = item;
            }
        }
        max
    }
question:
  type: choice
  prompt: "What does the PartialOrd bound allow the function body to do?"
  options:
    - "Compare two values of the generic type with the greater-than operator"
    - "Store values of the generic type in a vector without cloning"
    - "Pick the comparison at run time through a vtable"
    - "Defer type checking of the operator until the call"
  answer: 0
  explain: |
    The bound is a promise that the type can be compared, and only promised
    operations are legal inside a generic body. The concrete implementation is
    still chosen at compile time through monomorphization.
---
A generic function must work for every type it accepts, so the compiler lets the
body use only what the signature promises. A trait bound is that promise: saying
a type parameter implements PartialOrd tells the compiler that values of that
type can be compared, which makes the comparison operator legal inside the
function.

For each concrete type at a call site, the compiler generates a specialized copy
of the function, a process called monomorphization. The result is static
dispatch: the call goes straight to code compiled for that type, with no run
time lookup and no chance to forget an implementation. The price is a larger
binary and more compile time, because every instantiation is compiled
separately.

A trait object such as dyn Trait takes the other path: one compiled body, and
the concrete implementation is found through a vtable at run time.
