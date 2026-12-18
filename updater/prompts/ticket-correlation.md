# Task: correlate tickets with the specification

`/work/tickets/` holds a batch of up to 8 tickets, usually on related
subjects, from matrix-spec and the repositories of Matrix implementations.
Each ticket's id is its path there without `.toml`, e.g.
`github/matrix-org/matrix-spec/1234`, and its `mentions` list the MSCs,
endpoints and events it seems to mention. `/work/context.toml` describes
everything the batch mentions. `/spec` is a read-only checkout of the current
specification source, and `/work/mscs/` holds the text of the mentioned MSCs.

For each ticket, decide whether it is worth linking from the documentation of
those MSCs, endpoints or events: that is, whether it reports or discusses a
spec ambiguity, a divergence from the spec, a missing or partial
implementation, or a problem with the spec itself. Passing mentions, unrelated
bugs and support requests are not relevant. Judge each ticket on its own: the
others in the batch are only there to share the context.

Write `/work/out/correlations.toml` with one `[[ticket]]` entry for every
ticket in the batch, in exactly this format:

```toml
[[ticket]]
id = "github/matrix-org/matrix-spec/1234"
relevant = true
summary = "One sentence on what the ticket says about the spec."

# One per place the ticket should be linked from. Give exactly one of: msc;
# api and operation_id; or event.
[[ticket.link]]
msc = 4186
# Text copied exactly from the MSC (in /work/mscs/<number>.md) that the
# ticket concerns, or "".
quote = ""
reason = "Why the ticket matters there."

[[ticket.link]]
api = "client-server"
operation_id = "joinRoomById"
reason = "…"

[[ticket]]
id = "github/element-hq/synapse/5678"
relevant = false
summary = "A support request about configuring the media repository."
```

If a ticket isn't relevant, give `relevant = false`, a summary, and no links.
