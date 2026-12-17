# Task: correlate a ticket with the specification

`/work/ticket.toml` is a ticket from {{repository}}. `/work/context.toml`
lists the MSCs, endpoints and events it seems to mention. `/spec` is a
read-only checkout of the current specification source, and `/work/mscs/`
holds the text of the mentioned MSCs.

Decide whether the ticket is worth linking from the documentation of those
MSCs, endpoints or events: that is, whether it reports or discusses a spec
ambiguity, a divergence from the spec, a missing or partial implementation,
or a problem with the spec itself. Passing mentions, unrelated bugs and
support requests are not relevant.

Write `/work/out/correlation.toml` in exactly this format:

```toml
relevant = true
summary = "One sentence on what the ticket says about the spec."

# One per place the ticket should be linked from. Give exactly one of: msc;
# api and operation_id; or event.
[[link]]
msc = 4186
# Text copied exactly from the MSC (in /work/mscs/<number>.md) that the
# ticket concerns, or "".
quote = ""
reason = "Why the ticket matters there."

[[link]]
api = "client-server"
operation_id = "joinRoomById"
reason = "…"
```

If it isn't relevant, write `relevant = false`, a summary, and no links.
