import { defineConfig } from "astro/config";

export default defineConfig({
  // Static hosting: every route is a directory with an index.html.
  output: "static",
  trailingSlash: "ignore",
  build: { format: "directory" },
  // Pages are built from the data repo, not from content collections.
  devToolbar: { enabled: false },
});
