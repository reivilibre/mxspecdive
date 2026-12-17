# TODO

- Submodules should become `--filter=blob:none` submodules. For now they are
  full clones, since the playpen needs full history without network access.
- The daily job caches the sources' git directories (`data/.git/modules`)
  with `actions/cache`. Full clones of every implementation may outgrow the
  10 GB cache limit; blobless submodules would fix that.
- Use a GitHub App token instead of `GITHUB_TOKEN` for higher API rate
  limits (and GraphQL points).
- Divergence audits are per MSC and implementation, and only where the
  implementation's code mentions the MSC. Audits of the base spec (per
  endpoint or event) would need their own, much bigger, budget.
- The LLM proxy streams responses through tiny_http's chunked encoder, which
  buffers small writes; fine for correctness, but adds latency to streamed
  tokens.
- Anchor relocation gives up on passages it can't place by recording a job
  failure; a dedicated "gone" marker on anchors would be clearer.
- The web builder image only has Node; the web side should add whatever its
  build needs (Pagefind comes through npm).
