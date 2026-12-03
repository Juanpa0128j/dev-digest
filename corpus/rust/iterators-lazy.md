---
id: rust.iterators-lazy
track: rust
concept: Lazy iterator chains
source: https://doc.rust-lang.org/book/ch13-02-iterators.html
snippet:
  lang: rust
  code: |
    let v = vec![1, 2, 3, 4];
    let doubled: Vec<i32> = v
        .iter()
        .copied()
        .filter(|x| x % 2 == 0)
        .map(|x| x * 2)
        .collect();
question:
  type: choice
  prompt: "What is computed by the line that calls map, before collect runs?"
  options:
    - "Nothing; the adapters only build an iterator that collect later drives"
    - "Every element is doubled and stored in a temporary vector"
    - "The closures run once, but their results are discarded"
    - "The chain runs until the first item that fails the filter"
  answer: 0
  explain: |
    Adapters return a lazy iterator that does no work until a consuming method
    calls next, and collect is what pulls the items through. The filter and map
    closures run only as each item is pulled.
---
Iterator adapters such as map and filter do not process anything. They wrap the
previous iterator in a new value that remembers the closure, ready to produce
items when asked. The compiler even warns that an unused adapter chain must be
used, because building one and then dropping it has no effect.

A consuming method drives the chain. collect, sum, count, fold, and a for loop
all call next repeatedly, and each call pulls one item through every adapter in
order. That is why a chain of map and filter allocates no intermediate vector:
the closures run one item at a time and the results flow straight into the
consumer.

Laziness also pays off when the chain stops early. find and any stop pulling
once the answer is known, and take stops after a fixed count, so later elements
are never touched and their closures never run.
