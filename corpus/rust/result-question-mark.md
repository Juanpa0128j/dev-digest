---
id: rust.result-question-mark
track: rust
concept: Question mark propagation
source: https://doc.rust-lang.org/book/ch09-02-recoverable-errors-with-result.html
snippet:
  lang: rust
  code: |
    fn read(path: &str) -> Result<String, std::io::Error> {
        let text = std::fs::read_to_string(path)?;
        Ok(text.trim().to_owned())
    }

    fn main() -> Result<(), Box<dyn std::error::Error>> {
        println!("{}", read("notes.txt")?);
        Ok(())
    }
question:
  type: choice
  prompt: "What happens when the file cannot be read inside this function?"
  options:
    - "The error is converted and returned early from the function"
    - "The program panics and prints the error message"
    - "The error is logged and an empty string is returned"
    - "The error is stored and returned when the function finishes"
  answer: 0
  explain: |
    The question mark returns from the enclosing function on an error, after
    converting it with From, so the caller receives it. Nothing panics and no
    placeholder value is produced.
---
Result is an enum with two variants, Ok holding a success value and Err holding
a failure. Returning it makes failure part of the function type, so a caller
cannot ignore the possibility without deciding what to do, and no exception
machinery is involved.

The question mark operator is the short form of matching and returning early.
Applied to a Result, it evaluates to the inner value on Ok and continues; on Err
it returns from the enclosing function immediately, first converting the error
with the From trait into that function's error type. That conversion is why a
function can name one error type while calling helpers that fail in several
ways.

Because the operator returns early, it only compiles in a function whose return
type can carry the error: another Result, or an Option when it is used on an
Option. The main function may itself return a Result whose success type is unit,
and then the process exits with a failure status when the value is an error.
