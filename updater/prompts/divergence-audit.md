# Task: audit {{implementation}} against MSC{{number}}

`/work/msc.md` is MSC{{number}}, "{{title}}". `/repo` is a read-only checkout
of {{implementation}} at commit {{commit}}; its git metadata is at
`/repo.git`, so use `git --git-dir=/repo.git --work-tree=/repo …` for history.
`/work/overlay.toml`, if present, lists the MSC's changes to the specification
in structured form (endpoints by `api` and `operation_id`, schema changes by
JSON Pointer).
{{previous}}

Search the code (`rg` is available) for this implementation's support of the
MSC, and check it against the MSC: endpoints and their paths (stable and
unstable prefix), request and response fields, event types and content,
limits, error codes and behaviour.

Write `/work/out/support.toml` in exactly this format:

```toml
# One of: none, partial, full, unknown.
status = "partial"
# true if it is only implemented behind the unstable prefix or a feature flag.
unstable_only = true
summary = "One or two sentences on the state of support."

[[evidence]]
path = "path/in/repo.py"
line = 120
note = "What this shows."

# One per way the implementation diverges from the MSC.
[[divergence]]
# Must start with "msc{{number}}-", then a lowercase hyphenated slug. Keep the
# IDs of earlier divergences.
id = "msc{{number}}-ignores-limit"
title = "Doesn't enforce the 255-byte limit"
description = "How the implementation differs from the MSC, and the effect."
# One of: low, medium, high.
severity = "medium"
# Text copied exactly from /work/msc.md that the code diverges from, or "".
quote = "Servers MUST reject names longer than 255 bytes."
# true for an earlier divergence that the code no longer has.
fixed = false

[[divergence.code]]
path = "path/in/repo.py"
line = 88
note = "Where it happens."
```

Every earlier divergence that isn't already fixed must appear again, with
`fixed = true` if the code no longer diverges.
