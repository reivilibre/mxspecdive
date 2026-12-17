# Questions

Open questions, each with the answer chosen for now. Change any of them freely.

## Route for endpoints without a version

`/_matrix/client/versions` and `/.well-known/matrix/client` have no version
component, so `/api/client/versions` would be both their canonical route and an
abbreviation route. **Chosen:** a literal `unversioned` placeholder:
`/api/client/unversioned/versions`, `/api/well-known/unversioned/matrix/client`.

## Do merged MSCs count as "not closed"?

**Chosen:** yes. Merged MSCs are included; only MSCs closed without merging
are excluded (as are those numbered 2000 or below). Text is kept for all.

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
