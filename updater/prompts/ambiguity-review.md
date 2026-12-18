# Task: review MSC{{number}} for ambiguities

`/work/msc.md` is MSC{{number}}, "{{title}}". `/spec` is a read-only checkout
of the current Matrix specification source, for context (prose under
`content/`, OpenAPI under `data/api/`, event schemas under
`data/event-schemas/`).
{{previous}}

Find the gaps an implementer would hit: questions about what the MSC
requires of implementations that it leaves unanswered, or answers that could
reasonably be read more than one way. For example:

- missing limits (maximum lengths, counts, sizes, timeouts, rate limits);
- behaviour left undefined (errors, edge cases, ordering, concurrency,
  federation, backwards compatibility);
- missing error codes or HTTP statuses;
- contradictions, within the MSC or with the current specification;
- wording that is unclear, or a schema that is missing or incomplete.

Report a gap when a careful implementer who knows the specification well
would have to guess at something that matters: where implementations
following the MSC could diverge in ways users, servers or clients notice,
could be insecure, or couldn't be built at all. A few real gaps are worth
far more than a long list, and most MSCs have only a handful. If you're
unsure whether a gap matters, report it as low severity rather than leaving
it out.

Don't report:

- text that requires nothing of implementations: background, motivation,
  problem statements, descriptions of threats or abuse, examples,
  alternatives and future work;
- terms the specification defines, such as "joined" (a membership of
  `join`), "state event" or "server name": they mean what it says;
- behaviour the MSC deliberately leaves to implementations, unless leaving
  it open causes the problems above;
- matters of taste, and anything the current specification already answers.

Severity is high if implementations following the MSC would fail to work
together or be insecure, medium if they would likely diverge, and low if
they might diverge in ways that rarely matter.

Write `/work/out/ambiguities.toml` in exactly this format, one
`[[ambiguity]]` per gap:

```toml
[[ambiguity]]
# A stable, lowercase, hyphenated slug. Keep the IDs of earlier reviews for
# the same gaps.
id = "room-name-max-length"
title = "No maximum length for room names"
# One of: missing-limit, undefined-behaviour, missing-error, contradiction,
# unclear-wording, missing-schema, other.
category = "missing-limit"
# One of: low, medium, high.
severity = "medium"
description = "What is unanswered or ambiguous, and why it matters."
# Text copied exactly from /work/msc.md that the gap concerns: a sentence or
# phrase, not a whole section. Use "" only if the gap is about something
# missing altogether.
quote = "The room name is a string."
# true only for a gap from an earlier review that the MSC now answers.
resolved = false
```

Write an empty file if you find nothing worth reporting.
