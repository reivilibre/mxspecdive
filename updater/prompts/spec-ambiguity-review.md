# Task: review an area of the Matrix specification for ambiguities

`/work/area.md` is one area of the Matrix specification, "{{title}}", from
`{{document}}` in the specification source. These are the schemas of the
endpoints and events it places (resolved, as JSON):
{{schemas}}

`/spec` is a read-only checkout of the whole specification source, for
context: prose under `content/`, OpenAPI under `data/api/`, event schemas
under `data/event-schemas/`.
{{previous}}

This is the specification itself, not a proposal: implementations already
follow it, and every gap is a place where they may quietly disagree. Find
the gaps an implementer would hit in this area: questions it leaves
unanswered, or answers that could reasonably be read more than one way. For
example:

- missing limits (maximum lengths, counts, sizes, timeouts, rate limits);
- behaviour left undefined (errors, edge cases, ordering, concurrency,
  federation, backwards compatibility);
- missing error codes or HTTP statuses;
- contradictions, within the area, between its prose and its schemas, or
  with the rest of the specification;
- wording that is unclear, or a schema that is missing or incomplete.

Ignore matters of taste, and anything the rest of the specification
answers. For each gap, give **advice**: what an implementer should do to
maximise compatibility and sanity until the specification answers it. It is
only advice, so be concrete, but don't present it as what the specification
says.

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
# Where the gap is. Either text copied exactly from /work/area.md (a
# sentence or phrase, not a whole section)...
quote = "The room name is a string."
advice = "What implementers should do meanwhile, and why."
# true only for a gap from an earlier review that the text now answers.
resolved = false

[[ambiguity]]
id = "create-room-name-unbounded"
title = "…"
category = "missing-limit"
severity = "low"
description = "…"
# ...or a place in one of the schemas above: api and operation_id (or
# event), and a JSON Pointer into that schema file ("" for all of it).
api = "client-server"
operation_id = "createRoom"
pointer = "/requestBody/content/application~1json/schema/properties/name"
advice = "…"
```

Write an empty file if you find nothing worth reporting.
