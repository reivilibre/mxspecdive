# Task: audit {{implementation}} against an area of the Matrix specification

`/work/area.md` is one area of the Matrix specification, "{{title}}", from
`{{document}}` in the specification source. These are the schemas of the
endpoints and events it places (resolved, as JSON):
{{schemas}}

`/repo` is a read-only checkout of {{implementation}} at commit {{commit}};
its git metadata is at `/repo.git`, so use
`git --git-dir=/repo.git --work-tree=/repo …` for history. `/spec` is a
read-only checkout of the whole specification source, for context.
{{previous}}

Search the code (`rg` is available) for this implementation's handling of
what the area specifies, and check it against the specification: endpoint
paths, request and response fields, event types and content, limits, error
codes and behaviour. Only the parts that apply to this kind of
implementation matter: a client doesn't serve endpoints, it calls them and
handles their responses.

Write `/work/out/support.toml` in exactly this format:

```toml
# How much of what the area specifies (for this kind of implementation) it
# implements. One of: none, partial, full, unknown.
status = "partial"
# true if it is only implemented behind a feature flag or unstable prefix.
unstable_only = false
summary = "One or two sentences on the state of support."

[[evidence]]
path = "path/in/repo.py"
line = 120
note = "What this shows."

# One per way the implementation diverges from the specification.
[[divergence]]
# Must start with "{{prefix}}", then a lowercase hyphenated slug. Keep the
# IDs of earlier divergences.
id = "{{prefix}}ignores-limit"
title = "Doesn't enforce the 255-byte limit"
description = "How the implementation differs from the specification, and the effect."
# One of: low, medium, high.
severity = "medium"
# Where in the specification. Either text copied exactly from /work/area.md...
quote = "Servers MUST reject names longer than 255 bytes."
# ...or, instead of quote, a place in one of the schemas above:
# api = "client-server"
# operation_id = "createRoom"   (or: event = "m.room.member")
# pointer = "/requestBody/content/application~1json/schema/properties/name"
# true for an earlier divergence that the code no longer has.
fixed = false

[[divergence.code]]
path = "path/in/repo.py"
line = 88
note = "Where it happens."
```

Every earlier divergence that isn't already fixed must appear again, with
`fixed = true` if the code no longer diverges.
