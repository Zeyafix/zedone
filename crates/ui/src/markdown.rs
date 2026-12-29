#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link { label: String, url: String },
    ImagePlaceholder { alt: String, url: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading { level: u8, spans: Vec<InlineSpan> },
    Paragraph(Vec<InlineSpan>),
    BulletItem(Vec<InlineSpan>),
    OrderedItem { number: u32, spans: Vec<InlineSpan> },
    Quote(Vec<InlineSpan>),
    CodeBlock(String),
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarkdownDoc {
    pub blocks: Vec<MarkdownBlock>,
    pub safe_links: Vec<(String, String)>,
    pub remote_images: Vec<(String, Option<String>)>,
}

impl MarkdownBlock {
    pub fn plain_text(&self) -> String {
        match self {
            Self::Heading { spans, .. } | Self::Paragraph(spans) | Self::Quote(spans) => {
                spans_to_plain(spans)
            }
            Self::BulletItem(spans) => format!("• {}", spans_to_plain(spans)),
            Self::OrderedItem { number, spans } => format!("{number}. {}", spans_to_plain(spans)),
            Self::CodeBlock(code) => code.clone(),
            Self::Rule => "────────".to_owned(),
        }
    }
}

pub fn spans_to_plain(spans: &[InlineSpan]) -> String {
    let mut out = String::new();
    for span in spans {
        match span {
            InlineSpan::Text(s)
            | InlineSpan::Bold(s)
            | InlineSpan::Italic(s)
            | InlineSpan::Code(s) => out.push_str(s),
            InlineSpan::Link { label, .. } => out.push_str(label),
            InlineSpan::ImagePlaceholder { alt, .. } => {
                if alt.is_empty() {
                    out.push_str("[Изображение]");
                } else {
                    out.push_str("[Изображение: ");
                    out.push_str(alt);
                    out.push(']');
                }
            }
        }
    }
    out
}

pub fn safe_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with('.') || host.contains('@') && host.ends_with('@') {
        return None;
    }
    Some(trimmed.to_owned())
}

pub fn parse_markdown(source: &str) -> MarkdownDoc {
    let mut doc = MarkdownDoc::default();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        if trimmed.starts_with("```") {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            doc.blocks
                .push(MarkdownBlock::CodeBlock(code_lines.join("\n")));
            continue;
        }

        if is_thematic_rule(trimmed) {
            doc.blocks.push(MarkdownBlock::Rule);
            i += 1;
            continue;
        }

        if let Some((level, text)) = parse_heading(trimmed) {
            let spans = parse_inlines(text, &mut doc.safe_links, &mut doc.remote_images);
            doc.blocks.push(MarkdownBlock::Heading { level, spans });
            i += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('>').map(str::trim_start) {
            let mut quote_parts = vec![rest];
            i += 1;
            while i < lines.len() {
                let next = lines[i].trim();
                if let Some(r) = next.strip_prefix('>').map(str::trim_start) {
                    quote_parts.push(r);
                    i += 1;
                } else {
                    break;
                }
            }
            let joined = quote_parts.join("\n");
            let spans = parse_inlines(&joined, &mut doc.safe_links, &mut doc.remote_images);
            doc.blocks.push(MarkdownBlock::Quote(spans));
            continue;
        }

        if let Some(rest) = parse_bullet(trimmed) {
            let spans = parse_inlines(rest, &mut doc.safe_links, &mut doc.remote_images);
            doc.blocks.push(MarkdownBlock::BulletItem(spans));
            i += 1;
            continue;
        }

        if let Some((number, rest)) = parse_ordered(trimmed) {
            let spans = parse_inlines(rest, &mut doc.safe_links, &mut doc.remote_images);
            doc.blocks
                .push(MarkdownBlock::OrderedItem { number, spans });
            i += 1;
            continue;
        }

        let mut para_lines = vec![line];
        i += 1;
        while i < lines.len() {
            let next = lines[i];
            let nt = next.trim();
            if nt.is_empty()
                || nt.starts_with("```")
                || is_thematic_rule(nt)
                || parse_heading(nt).is_some()
                || nt.starts_with('>')
                || parse_bullet(nt).is_some()
                || parse_ordered(nt).is_some()
            {
                break;
            }
            para_lines.push(next);
            i += 1;
        }
        let joined = para_lines.join("\n");
        let spans = parse_inlines(&joined, &mut doc.safe_links, &mut doc.remote_images);
        doc.blocks.push(MarkdownBlock::Paragraph(spans));
    }

    doc
}

fn is_thematic_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let mut marker = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => marker = Some(ch),
                Some(m) if m == ch => {}
                _ => return false,
            }
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
        Some((hashes as u8, rest.trim()))
    } else {
        None
    }
}

fn parse_bullet(trimmed: &str) -> Option<&str> {
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(rest.trim_start());
        }
    }
    None
}

fn parse_ordered(trimmed: &str) -> Option<(u32, &str)> {
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 6 {
        return None;
    }
    let rest = &trimmed[digits..];
    let after = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))?;
    let number = trimmed[..digits].parse::<u32>().ok()?;
    Some((number, after.trim_start()))
}

fn parse_inlines(
    input: &str,
    safe_links: &mut Vec<(String, String)>,
    remote_images: &mut Vec<(String, Option<String>)>,
) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let mut text_buf = String::new();
    let bytes = input.as_bytes();
    let mut idx = 0usize;

    let flush_text = |buf: &mut String, out: &mut Vec<InlineSpan>| {
        if !buf.is_empty() {
            out.push(InlineSpan::Text(std::mem::take(buf)));
        }
    };

    while idx < bytes.len() {
        if bytes[idx] == b'\\' && idx + 1 < bytes.len() {
            let next_str = &input[idx + 1..];
            if let Some(ch) = next_str.chars().next() {
                text_buf.push(ch);
                idx += 1 + ch.len_utf8();
                continue;
            }
        }

        if bytes[idx] == b'`'
            && let Some(end) = input[idx + 1..].find('`')
        {
            flush_text(&mut text_buf, &mut out);
            out.push(InlineSpan::Code(input[idx + 1..idx + 1 + end].to_owned()));
            idx = idx + 2 + end;
            continue;
        }

        if input[idx..].starts_with("![")
            && let Some((alt, dest, consumed)) = parse_bracket_paren(&input[idx + 1..])
        {
            flush_text(&mut text_buf, &mut out);
            let url = safe_http_url(dest);
            remote_images.push((alt.to_owned(), url.clone()));
            out.push(InlineSpan::ImagePlaceholder {
                alt: alt.to_owned(),
                url,
            });
            idx += 1 + consumed;
            continue;
        }

        if bytes[idx] == b'['
            && let Some((label, dest, consumed)) = parse_bracket_paren(&input[idx..])
        {
            flush_text(&mut text_buf, &mut out);
            let has_nested_image = label.contains("![");
            let clean_label = if has_nested_image {
                "Открыть ссылку".to_owned()
            } else {
                label.to_owned()
            };
            if let Some(url) = safe_http_url(dest) {
                safe_links.push((clean_label.clone(), url.clone()));
                out.push(InlineSpan::Link {
                    label: clean_label,
                    url,
                });
                if has_nested_image {
                    let nested = parse_inlines(label, safe_links, remote_images);
                    out.extend(nested);
                }
            } else if has_nested_image {
                let nested = parse_inlines(label, safe_links, remote_images);
                out.extend(nested);
            } else {
                out.push(InlineSpan::Text(label.to_owned()));
            }
            idx += consumed;
            continue;
        }

        if (input[idx..].starts_with("**") || input[idx..].starts_with("__"))
            && let Some(end) = input[idx + 2..].find(&input[idx..idx + 2])
            && end > 0
        {
            flush_text(&mut text_buf, &mut out);
            out.push(InlineSpan::Bold(input[idx + 2..idx + 2 + end].to_owned()));
            idx = idx + 4 + end;
            continue;
        }

        if (bytes[idx] == b'*' || bytes[idx] == b'_')
            && let Some(end) = input[idx + 1..].find(bytes[idx] as char)
            && end > 0
        {
            flush_text(&mut text_buf, &mut out);
            out.push(InlineSpan::Italic(input[idx + 1..idx + 1 + end].to_owned()));
            idx = idx + 2 + end;
            continue;
        }

        if let Some(ch) = input[idx..].chars().next() {
            text_buf.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }

    flush_text(&mut text_buf, &mut out);
    out
}

fn parse_bracket_paren(slice: &str) -> Option<(&str, &str, usize)> {
    if !slice.starts_with('[') {
        return None;
    }
    let mut depth = 0usize;
    let mut close_bracket = None;
    for (pos, ch) in slice.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_bracket = Some(pos);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_b = close_bracket?;
    let after_b = &slice[close_b + 1..];
    if !after_b.starts_with('(') {
        return None;
    }
    let mut paren_depth = 0usize;
    let mut close_paren = None;
    for (pos, ch) in after_b.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                if paren_depth == 0 {
                    close_paren = Some(pos);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_p = close_paren?;
    let label = &slice[1..close_b];
    let raw_dest = after_b[1..close_p].trim();
    let dest = raw_dest
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c| c == '<' || c == '>');
    let consumed = close_b + 1 + close_p + 1;
    Some((label, dest, consumed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_safe_markdown_blocks_and_filters_unsafe_links_and_html() {
        let src = "\
# Заголовок

Обычный **жирный** и *курсив* и `код`.
<script>alert(1)</script>
[Безопасная](https://example.com/docs?q=1)
[Опасная](javascript:alert(1))
[Локальная](file:///C:/secret.txt)
![Схема](https://example.com/img.png)
![Плохое](data:image/png;base64,AAAA)

- Первый пункт
- Второй пункт

1. Шаг один
> Цитата

```
let x = 1;
```
---
";
        let doc = parse_markdown(src);
        assert_eq!(
            doc.safe_links,
            vec![(
                "Безопасная".to_owned(),
                "https://example.com/docs?q=1".to_owned()
            )]
        );
        assert_eq!(
            doc.remote_images,
            vec![
                (
                    "Схема".to_owned(),
                    Some("https://example.com/img.png".to_owned())
                ),
                ("Плохое".to_owned(), None),
            ]
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::Heading { level: 1, .. }))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::BulletItem(_)))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::OrderedItem { number: 1, .. }))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::Quote(_)))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::CodeBlock(c) if c.contains("let x = 1")))
        );
        assert!(doc.blocks.iter().any(|b| matches!(b, MarkdownBlock::Rule)));
        let plain: String = doc
            .blocks
            .iter()
            .map(MarkdownBlock::plain_text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(plain.contains("<script>alert(1)</script>"));
        assert!(plain.contains("Опасная"));
        assert!(!plain.contains("javascript:"));
    }

    #[test]
    fn validates_http_urls_strictly() {
        assert_eq!(
            safe_http_url("https://zedone.app/path"),
            Some("https://zedone.app/path".to_owned())
        );
        assert_eq!(
            safe_http_url("http://127.0.0.1:8080/x"),
            Some("http://127.0.0.1:8080/x".to_owned())
        );
        assert_eq!(safe_http_url("javascript:alert(1)"), None);
        assert_eq!(safe_http_url("data:text/html,hi"), None);
        assert_eq!(safe_http_url("file:///etc/passwd"), None);
        assert_eq!(safe_http_url("https://bad host/a"), None);
        assert_eq!(safe_http_url("https://"), None);
    }
}
