# Task: convert MSC{{number}} into specification changes

`/work/msc.md` is MSC{{number}}, "{{title}}": a proposal to change the Matrix
specification. `/work/spec` is a git checkout of the specification source
(matrix-spec) at the commit the proposal will be applied to.
{{builds_on}}{{previous}}

Edit the schemas in `/work/spec` so that they read as if this MSC had been
accepted, following the existing conventions closely, and describe every
other change it makes in blocks (below):

- Endpoints are OpenAPI 3.1 YAML under `data/api/<api>/`. Add new endpoints
  to the most fitting existing file, or a new file named like its
  neighbours, with an `operationId` in the same style as the others.
  Changed request or response schemas are edited in place, including shared
  definitions under `definitions/`.
- Event schemas are JSON Schema YAML under `data/event-schemas/schema/`, with
  examples under `data/event-schemas/examples/`. New room events inline the
  state or room event base schema as their neighbours do.
- Put new endpoints at their proposed *stable* path (for example
  `/_matrix/client/v1/...`), never the unstable `/unstable/org.matrix.msc...`
  prefix.
- Only make structural changes: new or removed endpoints, events,
  parameters and properties, and changed types, formats, enums, limits and
  required fields. New things get descriptions of their own, but don't
  reword the descriptions of existing ones: say what changes in a block.
- Don't add `x-addedInMatrixVersion` or changelog entries: the MSC isn't in a
  release yet.
- Only change files under `data/`; the prose under `content/` stays as it
  is. Don't commit; the pipeline takes the diff.

Only express what the MSC actually says. Where it is silent or vague, don't
invent detail: leave the gap and mention it in the notes.

Then write `/work/out/conversion.toml` in exactly this format:

```toml
# Anything you could not express, or chose to leave out.
notes = ["…"]

# One per new endpoint: the unstable path implementations use for it while
# the MSC is in review (usually given in the MSC's "Unstable prefix" section).
[[alias]]
method = "POST"
stable_path = "/_matrix/client/v1/example/{roomId}"
unstable_path = "/_matrix/client/unstable/org.matrix.msc{{number}}/example/{roomId}"

# One per new event, giving its kind: "state", "message", "ephemeral",
# "to-device", "account-data" or "other". State and message events must
# inline the state or room event schema.
[[event_kind]]
event = "m.example"
kind = "account-data"

# The unstable names implementations use meanwhile for the event types and
# fields the MSC adds, if it gives any. An event type has pointer "";
# a field is a JSON Pointer into the resolved event schema (or, with `api`
# and `operation_id` instead of `event`, the resolved endpoint).
[[unstable]]
event = "m.example"
pointer = ""
unstable = "org.matrix.msc{{number}}.example"

[[unstable]]
event = "m.room.member"
pointer = "/properties/content/properties/m.example"
unstable = "org.matrix.msc{{number}}.example"

# What the MSC changes beyond the schemas: behaviour, rules, algorithms,
# rewordings. Each block shows at the place it is about, so place it as
# precisely as you can: a field or parameter (`pointer` to it), a whole
# endpoint or event (`pointer = ""`), or a paragraph of the prose (`document`
# under /work/spec and a short `quote` copied exactly from it; the block
# shows after that paragraph).
[[block]]
api = "client-server"
operation_id = "getExample"
pointer = "/parameters/0"
text = "Servers MUST reject values longer than 255 bytes with `M_INVALID_PARAM`."

[[block]]
document = "content/client-server-api/_index.md"
quote = "Clients SHOULD retry the request"
text = """
Clients MUST NOT retry the request if the server responds with
`M_EXAMPLE`.
"""
```

Write block text in the spec's own voice, as what will be true once the
MSC is accepted: short markdown, a paragraph or two, without "this MSC"
or "the proposal". Blocks are labelled with the MSC already. Don't repeat
what the schema changes already show (a new property with its own
description needs no block), and don't split one change over many blocks.
Endpoints and events the MSC adds are already shown as part of it, so give
them no blocks: write how they behave into their own `description`s in the
schema instead. Blocks are only for things that exist without the MSC.

If the MSC proposes no changes to the specification, leave `/work/spec`
untouched, write no blocks, and say why in the notes.

If the MSC builds on other MSCs that aren't in `/work/spec` yet, so that it
can't be expressed properly without their changes (it extends an endpoint or
event another MSC adds, say), don't convert it. Instead, write only
`/work/out/conversion.toml` with the MSCs it needs, and say why in the notes:

```toml
requires = [1234]
notes = ["Extends the `m.example` event that MSC1234 adds."]
```

It will be converted again later, once their changes are in `/work/spec`.
Only do this for MSCs it really depends on, not ones it merely mentions.
