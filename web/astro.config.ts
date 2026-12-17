import { defineConfig } from "astro/config";

export default defineConfig({
  // Static hosting: every route is a directory with an index.html.
  output: "static",
  trailingSlash: "ignore",
  build: { format: "directory" },
  // TODO: a custom 404 page, if the hosting ever supports one (TODO.md).
  // Pages are built from the data repo, not from content collections.
  devToolbar: { enabled: false },
});
