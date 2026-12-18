# Questions

Open questions, each with the answer chosen for now. Change any of them freely.

## Route for endpoints without a version

`/_matrix/client/versions` and `/.well-known/matrix/client` have no version
component, so `/api/client/versions` would be both their canonical route and an
abbreviation route. **Chosen:** a literal `unversioned` placeholder:
`/api/client/unversioned/versions`, `/api/well-known/unversioned/matrix/client`.

## Which MSCs are included

**Decided:** an MSC is excluded if it was closed without merging, is numbered
2000 or below, or is already in matrix-spec `main` (which the site renders).
"In the spec" means the `merged` label, which marks an MSC whose *spec* PR
has merged; the MSC's own PR merging after FCP doesn't count. The label is
applied by hand, so `msd.toml` has `in_spec` / `not_in_spec` overrides. Text
is kept for every MSC.

## MSC number vs pull request number

**Chosen:** the number in the title (`MSC4186: …`), falling back to the
proposal file's name. Pull requests with neither are not MSCs and are skipped.

## Which review threads to keep

**Chosen:** only unresolved threads, and only for included, open MSCs.

## Verifying the Maki download

**Chosen:** the playpen image pins Maki's version (bumped by Renovate) and
checks the download against the release's own `sha256sums.txt`. Pinning our
own hash would be stronger, but Renovate can't update it, so every bump would
need a manual edit.

## Image names and the data repo's name

**Chosen:** images are `ghcr.io/<owner>/mxspecdive-{updater,playpen,web-builder}`
for the repository's owner; the data repo defaults to `<owner>/mxspecdive-data`
(override with the `DATA_REPOSITORY` variable). `msd.toml`'s default playpen
image (`ghcr.io/reivilibre/…`) is only for local runs; CI sets
`MSD_PLAYPEN_IMAGE`.

## LLM provider protocol

**Chosen:** OpenAI-compatible (`[llm] protocol = "openai"`); Anthropic's API
is also supported by the proxy. The provider's URL, key and model are
secrets.

## Which tickets go to the LLM

**Chosen:** all issues (not pull requests) from matrix-spec and the
implementation repos are copied with their deterministic mentions, but only
open ones that mention an MSC, endpoint or event are sent for correlation.
They go in batches of up to 8 similar tickets (by TF-IDF cosine similarity,
counting shared mentions double) to share an agent run and its context;
each ticket keeps its own provenance, so staleness is still per ticket. A
few batches (`budget.ticket_correlations`) go first in every run.

## Divergence audit scope

**Chosen:** one audit per (MSC, implementation), only where the
implementation's code mentions the MSC (`git grep msc1234`); its support
status goes in `msc/<n>/support/<implementation>.toml`, divergences in
`divergence/<implementation>/msc<n>-<slug>.toml`. Previously open divergences
must be re-listed by the agent (or marked fixed); none are ever deleted.

## Data formats

**Chosen:** TOML for everything, except resolved schemas
(`spec/operations/…/*.json`, `spec/events/*.json`), which are JSON because
TOML has no null. Schema values inside `overlay.toml` are JSON strings, for
the same reason.

## Agent memory scopes

**Chosen:** Maki's built-in memory, persisted per kind of task under
`agent-memory/<scope>/`: `spec-conversion`, `ambiguity-review` (MSCs and spec
areas together), `ticket-correlation`, and `divergence-audit/<implementation>`
(MSC and spec audits together). Only kept after a successful job, capped at
100 notes / 512 KiB per scope, committed separately, and not a job input.
It relies on Maki's memory path (`projects/<name>-<fnv1a64(root)>`), checked
against Maki's own test vectors; if Maki changes it, msd logs a warning and
memory stops persisting rather than anything breaking.

## Spec area budgets

**Chosen:** 8 area ambiguity reviews and 2 area divergence audits per run;
area audits refresh every 180 days. With six implementations that's roughly
450 audits, so about seven or eight months for the first pass.

## Where the data schema lives

**Chosen:** the updater's model types are the source of truth. `msd schema`
prints a JSON Schema of every file kind (committed as
`schema/data.schema.json`, kept current by a test); the site generates its
TypeScript types from it and checks every TOML file against it at build time.

## Spec prose pages

**Chosen:** the vision has no route for spec prose, but text changes,
area reviews and area divergences need a home, so each spec area gets a page
at `/spec/<document>/<heading>` (e.g.
`/spec/client-server-api/modules/report_content/intro`). Endpoint and event
pages link to the areas that place them, and links in the spec's prose are
rewritten to this site's pages where possible, else to spec.matrix.org.

## Notes in text

**Chosen:** an icon marker at the end of the paragraph holding the anchored
quote (never inside it, so markdown is never split), linking to the note in
a list after the text, with a CSS-only peek on hover or focus. Icons: bug for
tickets, split for divergences, question mark for ambiguities, speech bubble
for review threads. Proposed text changes show after the paragraph they
change, struck through and rewritten.

## Search

**Chosen:** Pagefind's Default UI, which can be given the header form's
`?q=`. Its newer Component UI can't yet. Search needs JavaScript; everything
else works without it.

## MSCs that build on other MSCs

**Chosen:** the conversion agent can stop and list the MSCs it needs
(`requires`); the conversion is redone once theirs are up to date, on a
checkout with their patches applied. Its patch and overlay hold only its own
changes, not theirs. Only included MSCs can be required: for one already in
the spec, closed, or unknown, the agent is told to convert without it and
note what's missing.
