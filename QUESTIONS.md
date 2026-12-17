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
