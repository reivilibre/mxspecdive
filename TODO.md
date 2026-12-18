# TODO

- Submodules should become `--filter=blob:none` submodules. For now they are
  full clones, since the playpen needs full history without network access.
- The daily job caches the sources' git directories (`data/.git/modules`)
  with `actions/cache`. Full clones of every implementation may outgrow the
  10 GB cache limit; blobless submodules would fix that.
- Use a GitHub App token instead of `GITHUB_TOKEN` for higher API rate
  limits (and GraphQL points).
- The LLM proxy streams responses through tiny_http's chunked encoder, which
  buffers small writes; fine for correctness, but adds latency to streamed
  tokens.
- Anchor relocation gives up on passages it can't place by recording a job
  failure; a dedicated "gone" marker on anchors would be clearer.
- Custom 404 page: the hosting serves static files only, so the site has
  none (see the `TODO` in `web/astro.config.ts`). The site never redirects.
- A Tufte-style sidenotes mode for notes on wide screens; for now notes are
  markers (with a peek on hover or focus) linking to a list after the text.
- Room version pills (`room v9`) only come from the room version fragments'
  shortcodes; the data has no structured room versions yet.
- PR #4379 is stored as "MSC 0": its proposal file is the template
  (`0000-proposal-template.md`), so the number falls back to 0. Pull requests
  whose number comes out as 0 should probably be skipped.
- The site doesn't render an MSC's prose changes (`text-inserted`,
  `text-changed`, `text-removed` in `overlay.toml`) anywhere yet; only schema
  and endpoint changes show. Documents an MSC adds outright have nowhere to go
  even once they do: MSC4603's conversion writes a whole
  `content/rooms/v13.md`, which needs a page of its own (proposed, like
  MSC-only endpoints).
- Conversions number new room versions themselves (MSC4603 became v13), so
  two MSCs could both claim the same number. A placeholder version
  (`vNext`/`vFuture`) per MSC, numbered only when the MSC is merged, would
  avoid that.
