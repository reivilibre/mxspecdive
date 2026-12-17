# Task: review MSC{{number}} for ambiguities

`/work/msc.md` is MSC{{number}}, "{{title}}". `/spec` is a read-only checkout
of the current Matrix specification source, for context (prose under
`content/`, OpenAPI under `data/api/`, event schemas under
`data/event-schemas/`).
{{previous}}

Find the gaps an implementer would hit: questions the MSC leaves unanswered,
or answers that could reasonably be read more than one way. For example:

- missing limits (maximum lengths, counts, sizes, timeouts, rate limits);
- behaviour left undefined (errors, edge cases, ordering, concurrency,
  federation, backwards compatibility);
- missing error codes or HTTP statuses;
- contradictions, within the MSC or with the current specification;
- wording that is unclear, or a schema that is missing or incomplete.

Ignore matters of taste, and anything the current specification already
answers. For each gap, give **advice**: what an implementer should do to
maximise compatibility and sanity until the MSC answers it. It is only advice,
so be concrete, but don't present it as what the MSC says.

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
advice = "What implementers should do meanwhile, and why."
# true only for a gap from an earlier review that the MSC now answers.
resolved = false
```

Write an empty file if you find nothing worth reporting.
