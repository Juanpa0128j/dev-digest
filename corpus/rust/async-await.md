---
id: rust.async-await
track: rust
concept: Async and await
source: https://doc.rust-lang.org/book/ch17-01-futures-and-syntax.html
snippet:
  lang: rust
  code: |
    async fn fetch(url: &str) -> Result<String, reqwest::Error> {
        let body = reqwest::get(url).await?.text().await?;
        Ok(body)
    }

    #[tokio::main]
    async fn main() -> Result<(), reqwest::Error> {
        let page = fetch("https://example.com").await?;
        println!("{} bytes", page.len());
        Ok(())
    }
question:
  type: choice
  prompt: "What happens if the call to fetch is written without await?"
  options:
    - "It returns a future that has not done any network work yet"
    - "It performs the request and blocks the thread until it completes"
    - "It panics, because futures must be awaited where they are created"
    - "It returns the body and drops the unused future"
  answer: 0
  explain: |
    An async function only builds a future; its body runs when a runtime polls
    it, and await is what requests that polling. Nothing runs and nothing blocks
    until the future is driven.
---
An async function is an ordinary function that returns a future. Calling it does
no work: the body becomes a state machine holding the arguments and whatever
local state it needs, and it advances only when something polls it. Dropping the
future before anyone polls it simply cancels the work.

Await is where a task can pause. It polls the inner future and, if that future is
not ready, hands control back to the runtime so another task can run on the same
thread; when the awaited operation completes, the task resumes after the await.
One consequence is that a blocking call inside async code stalls every task on
that thread, so async code should use async input and output.

A runtime does the polling. Since main cannot be async, a macro such as tokio's
main attribute rewrites it into a normal main that builds a runtime and blocks on
the future. Without a runtime, a future never makes progress.
