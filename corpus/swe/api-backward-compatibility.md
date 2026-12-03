---
id: swe.api-backward-compatibility
track: swe
concept: API compatibility
source: https://google.aip.dev/180
snippet:
  lang: text
  code: |
    safe:      add optional field "nickname"
    safe:      add a new endpoint
    breaking:  remove field "email"
    breaking:  change "age" from integer to string
    breaking:  make optional "region" required
question:
  type: choice
  prompt: A team changes a response field from an integer to a string on the same endpoint. Why is this breaking?
  options:
    - A type change is backward compatible if the field name stays the same
    - Clients parsing the old type will fail or misread the value
    - Only request fields are covered by compatibility promises
    - The endpoint path changed, so old clients receive a redirect
  answer: 1
  explain: |
    Existing clients were written against the integer contract. The name is
    unchanged, but their parsing and comparisons now receive a different type,
    so they break without any code change on their side.
---
An API is a contract with clients you do not control. Adding an optional field or a new endpoint is usually backward compatible, because existing clients can ignore what they do not know. Removing a field, renaming one, changing its type, or making an optional request field required breaks clients that still depend on the old shape.

Some changes look additive but are not. Tightening validation, changing default behavior, or adding an enum value that old clients cannot parse can break consumers even though the schema grew. The test is not whether the diff adds lines; it is whether an existing request or response still behaves the same.

The usual escape hatch is versioning: keep the old contract served while clients migrate. That only works with a deprecation window long enough for real clients to move, plus telemetry showing who still calls the old version. Breaking changes without a migration path are outages scheduled for later.
