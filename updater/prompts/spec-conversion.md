# Task: convert MSC{{number}} into specification changes

`/work/msc.md` is MSC{{number}}, "{{title}}": a proposal to change the Matrix
specification. `/work/spec` is a git checkout of the specification source
(matrix-spec) at the commit the proposal will be applied to.
{{builds_on}}{{previous}}

Edit the files in `/work/spec` so that they read as if this MSC had been
accepted, following the existing conventions closely:

- Endpoints are OpenAPI 3.1 YAML under `data/api/<api>/`. Add new endpoints
  to the most fitting existing file, or a new file named like its
  neighbours, with an `operationId` in the same style as the others.
  Changed request or response schemas are edited in place, including shared
  definitions under `definitions/`.
- Event schemas are JSON Schema YAML under `data/event-schemas/schema/`, with
  examples under `data/event-schemas/examples/`.
- Prose is Hugo markdown under `content/`. New endpoints and events also need
  their `{{% http-api %}}` or `{{% event %}}` shortcode placed in the right
  section.
- Put new endpoints at their proposed *stable* path (for example
  `/_matrix/client/v1/...`), never the unstable `/unstable/org.matrix.msc...`
  prefix.
- Don't add `x-addedInMatrixVersion` or changelog entries: the MSC isn't in a
  release yet.
- Only change files under `data/` and `content/`. Don't commit; the pipeline
  takes the diff.

Only express what the MSC actually says. Where it is silent or vague, don't
invent detail: leave the gap and mention it in the notes.

Then write `/work/out/conversion.toml` in exactly this format:

```toml
# Anything you could not express in the spec's format, or chose to leave out.
notes = ["…"]

# One per new endpoint: the unstable path implementations use for it while
# the MSC is in review (usually given in the MSC's "Unstable prefix" section).
[[alias]]
method = "POST"
stable_path = "/_matrix/client/v1/example/{roomId}"
unstable_path = "/_matrix/client/unstable/org.matrix.msc{{number}}/example/{roomId}"
```

If the MSC proposes no changes to the specification's text or schemas, leave
`/work/spec` untouched and say why in the notes.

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
