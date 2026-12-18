//! Splits (Hugo) markdown into blocks — paragraphs, headings, fenced code,
//! front matter — keeping each block's byte range and the ID of the heading
//! it sits under.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    FrontMatter,
    Heading,
    Code,
    Paragraph,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub start: usize,
    /// Exclusive, and excludes the trailing newline.
    pub end: usize,
    /// ID of the nearest heading above (or of this heading itself).
    pub heading: Option<String>,
}

impl Block {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }
}

pub fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut heading: Option<String> = None;
    let mut lines = line_ranges(text).peekable();
    let mut paragraph: Option<(usize, usize)> = None;

    let flush =
        |paragraph: &mut Option<(usize, usize)>, out: &mut Vec<Block>, heading: &Option<String>| {
            if let Some((start, end)) = paragraph.take() {
                out.push(Block {
                    kind: BlockKind::Paragraph,
                    start,
                    end,
                    heading: heading.clone(),
                });
            }
        };

    let mut first = true;
    while let Some((start, end)) = lines.next() {
        let line = &text[start..end];
        let trimmed = line.trim_start();
        if first && line == "---" {
            // Front matter runs to the next `---`.
            let mut block_end = end;
            for (s, e) in lines.by_ref() {
                block_end = e;
                if &text[s..e] == "---" {
                    break;
                }
            }
            out.push(Block {
                kind: BlockKind::FrontMatter,
                start,
                end: block_end,
                heading: None,
            });
            first = false;
            continue;
        }
        first = false;
        if let Some(fence) = fence_marker(trimmed) {
            flush(&mut paragraph, &mut out, &heading);
            let mut block_end = end;
            for (s, e) in lines.by_ref() {
                block_end = e;
                if text[s..e].trim_start().starts_with(fence) {
                    break;
                }
            }
            out.push(Block {
                kind: BlockKind::Code,
                start,
                end: block_end,
                heading: heading.clone(),
            });
        } else if trimmed.starts_with('#') && heading_level(trimmed).is_some() {
            flush(&mut paragraph, &mut out, &heading);
            heading = Some(heading_id(trimmed));
            out.push(Block {
                kind: BlockKind::Heading,
                start,
                end,
                heading: heading.clone(),
            });
        } else if line.trim().is_empty() {
            flush(&mut paragraph, &mut out, &heading);
        } else {
            paragraph = Some(match paragraph {
                Some((s, _)) => (s, end),
                None => (start, end),
            });
        }
    }
    flush(&mut paragraph, &mut out, &heading);
    out
}

/// The heading ID in effect at byte `offset`.
pub fn heading_at(text: &str, offset: usize) -> Option<String> {
    blocks(text)
        .into_iter()
        .take_while(|b| b.start <= offset)
        .last()
        .and_then(|b| b.heading)
}

fn line_ranges(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut position = 0;
    std::iter::from_fn(move || {
        if position >= text.len() {
            return None;
        }
        let start = position;
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        position = end + 1;
        Some((start, end))
    })
}

fn fence_marker(line: &str) -> Option<&'static str> {
    if line.starts_with("```") {
        Some("```")
    } else if line.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

pub fn heading_level(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
}

/// The ID Hugo gives a heading line: an explicit `{#id}`, else goldmark's
/// automatic one.
pub fn heading_id(line: &str) -> String {
    let (title, id) = heading_parts(line);
    if let Some(id) = id {
        return id.to_owned();
    }
    let mut id = String::new();
    for c in decode_entities(title).chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            id.extend(c.to_lowercase());
        } else if c.is_whitespace() {
            id.push('-');
        }
    }
    id
}

/// Text with HTML character references (`&gt;`, `&#62;`) replaced by the
/// characters they stand for. Only the few named ones the spec uses are known.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').and_then(|semi| {
            let c = match &rest[1..semi] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                name => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, semi))
        });
        match decoded {
            Some((c, semi)) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A heading line's title, without its trailing attribute block (`{#id}`,
/// `{id="id" .class}`), and the ID that block gives, if any.
pub fn heading_parts(line: &str) -> (&str, Option<&str>) {
    let title = line.trim_start_matches('#').trim();
    let Some(open) = title.rfind('{').filter(|_| title.ends_with('}')) else {
        return (title, None);
    };
    let mut id = None;
    for attribute in title[open + 1..title.len() - 1].split_whitespace() {
        if let Some(value) = attribute.strip_prefix('#') {
            id = Some(value);
        } else if let Some(value) = attribute.strip_prefix("id=") {
            id = Some(value.trim_matches('"'));
        } else if !attribute.starts_with('.') && !attribute.contains('=') {
            // Not an attribute block, just braces.
            return (title, None);
        }
    }
    (title[..open].trim_end(), id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "---\ntitle: X\n---\n\n# Client-Server API\n\nFirst para\nwraps.\n\n\
                       ```json\n{\n\n}\n```\n\n### Room names {#room-names}\n\nLimit `255`.\n";

    #[test]
    fn splits_into_blocks_with_headings() {
        let blocks = blocks(DOC);
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [
                BlockKind::FrontMatter,
                BlockKind::Heading,
                BlockKind::Paragraph,
                BlockKind::Code,
                BlockKind::Heading,
                BlockKind::Paragraph
            ]
        );
        assert_eq!(blocks[2].text(DOC), "First para\nwraps.");
        assert_eq!(blocks[2].heading.as_deref(), Some("client-server-api"));
        assert_eq!(blocks[3].text(DOC), "```json\n{\n\n}\n```");
        assert_eq!(blocks[5].heading.as_deref(), Some("room-names"));
    }

    #[test]
    fn heading_ids_follow_goldmark() {
        assert_eq!(
            heading_id("## `m.room.member` & friends"),
            "mroommember--friends"
        );
        assert_eq!(heading_id("# Room Versions 1.2"), "room-versions-12");
    }

    #[test]
    fn heading_ids_from_attributes() {
        assert_eq!(
            heading_id("#### Login {id=\"legacy-login\"}"),
            "legacy-login"
        );
        assert_eq!(heading_id("## Hooks {#hooks .wide}"), "hooks");
        assert_eq!(heading_id("## Sets {1, 2}"), "sets-1-2");
    }

    #[test]
    fn heading_ids_decode_entities() {
        assert_eq!(
            heading_id("### Homeserver -&gt; Application Service API"),
            "homeserver---application-service-api"
        );
    }

    #[test]
    fn heading_at_offset() {
        let offset = DOC.find("Limit").unwrap();
        assert_eq!(heading_at(DOC, offset).as_deref(), Some("room-names"));
    }
}
