# Workflows

- `ci.yml`: formatting, lints and tests for the updater; types and tests for
  the site.
- `image-updater.yml`, `image-playpen.yml`, `image-web-builder.yml`: build
  the container images onto GHCR (via `build-image.yml`) when they change on
  `main`.
- `update.yml`: the daily data job, which then calls `deploy.yml`.
- `deploy.yml`: builds the site from the data repo and uploads it; runs when
  the site changes on `main`, and when called by `update.yml`.

All but `ci.yml` and `build-image.yml` can also be run by hand from the
Actions tab (or `gh workflow run <file>`).
- `renovate.yml`: the monthly dependency bump pull request.

## Secrets

- `DATA_DEPLOY_KEY`: private SSH deploy key for the data repo, with write
  access.
- `MSD_LLM_BASE_URL`: base URL of the LLM provider's API (OpenAI- or
  Anthropic-compatible, per `[llm] protocol` in `msd.toml`), e.g.
  `https://api.example.com/v1`.
- `MSD_LLM_API_KEY`: the LLM provider's API key. Only the updater's proxy
  sees it, never the agent.
- `MSD_LLM_MODEL`: the model ID to use.
- `DEPLOY_ENDPOINT`: URL the site tarball is POSTed to.
- `DEPLOY_TOKEN`: bearer token for that endpoint.
- `DEPLOY_DOMAIN`: domain to deploy the site to (sent as `X-Domain`).
- `RENOVATE_TOKEN` (optional): a token for Renovate that can update workflow
  files and whose pull requests trigger CI. Without it, Renovate falls back
  to `GITHUB_TOKEN`.

## Variables

- `DATA_REPOSITORY` (optional): the data repo as `owner/name`. Defaults to
  `<owner>/mxspecdive-data`.

## Other set-up

- The container images are private by default on GHCR; the workflows log in
  with `GITHUB_TOKEN` to pull them.
- Without the LLM secrets, the daily job still runs every deterministic step
  and skips the LLM jobs.
