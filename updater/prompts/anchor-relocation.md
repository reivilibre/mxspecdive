# Task: relocate quotes in a changed document

`/work/document.md` is the current text of a document. Earlier annotations
quoted passages of an older version of it, and those passages can no longer
be found automatically. `/work/orphans.toml` lists them, each with its
`exact` quote and some `prefix` and `suffix` context.

For each, find the passage in the current document that now says the same
thing (it may have been reworded or moved), or decide that it is gone.

Write `/work/out/relocated.toml` in exactly this format, one entry per
orphan:

```toml
[[anchor]]
id = "the orphan's id"
# Text copied exactly from /work/document.md, or "" if the passage is gone.
quote = "…"
```
