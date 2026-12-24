//! `MEDIA:` tags: how an answer of the agent names a file on the server that belongs into it.
//!
//! The rules are those of the official desktop app, except that only absolute paths count and that a tag in code, in
//! the address of a link or in HTML stays text.

use super::markdown::{Inline, inlines, literals, new_blocks};
use super::text::{QUOTES, file_name};
use crate::model::AttachmentChip;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::borrow::Cow;
use std::ops::Range;

const TAG: &str = "MEDIA:";
/// The address of a tag for the window. No server and no other program knows it.
const ADDRESS: &str = "hermes-media:";
/// What the window can draw.
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"];
/// Other endings that tell where a path with spaces ends. The desktop app and the server know the same ones.
const FILES: [&str; 53] = [
    "svg", "avif", "heic", "mp4", "mov", "avi", "mkv", "webm", "3gp", "mp3", "m2a", "wav", "ogg", "opus", "m4a",
    "flac", "pdf", "docx", "doc", "odt", "rtf", "txt", "md", "epub", "xlsx", "xls", "ods", "csv", "tsv", "json", "xml",
    "yaml", "yml", "kmz", "kml", "geojson", "gpx", "pptx", "ppt", "odp", "key", "zip", "tar", "gz", "tgz", "bz2", "xz",
    "7z", "rar", "apk", "ipa", "html", "htm",
];

/// The answer with each tag as a picture link that [`media`] understands. While the answer is `streaming`, tags in its
/// unfinished last line stay as they are, and a last line that begins with one is left out.
pub fn with_media(markdown: &str, streaming: bool) -> Cow<'_, str> {
    let unfinished = streaming && !markdown.ends_with('\n');
    let begun = unfinished && (1..TAG.len()).any(|end| markdown.ends_with(&TAG[..end]));
    if !markdown.contains(TAG) && !begun {
        return markdown.into();
    }
    let last = markdown.rfind('\n').map_or(0, |end| end + 1);
    // Tags count up to here.
    let whole = if unfinished { last } else { markdown.len() };
    let mut markdown = markdown;
    let mut parts = inlines(markdown);
    if unfinished {
        let line = parts.iter().filter_map(|part| part.lines.last()).find(|line| line.start >= last);
        if line.is_some_and(|line| !markdown[last..line.start].contains('|') && may_begin(&markdown[line.clone()])) {
            markdown = &markdown[..last];
            parts = inlines(markdown);
        }
    }
    let mut out = String::new();
    let mut done = 0;
    for part in parts {
        for (range, text) in edits(markdown, &part, whole) {
            out.push_str(&markdown[done..range.start]);
            out.push_str(&text);
            done = range.end;
        }
    }
    if done == 0 {
        return markdown.into();
    }
    out.push_str(&markdown[done..]);
    out.into()
}

/// The file behind an address of [`with_media`], and the tag as the agent wrote it.
pub fn media(address: &str) -> Option<(AttachmentChip, String)> {
    let tag = percent_decode_str(address.strip_prefix(ADDRESS)?).decode_utf8().ok()?;
    let found = tags(&tag).into_iter().next().filter(|found| found.range == (0..tag.len()))?;
    let image = ending(found.path).is_some_and(|ending| PICTURES.contains(&ending.as_str()));
    let chip = AttachmentChip { name: file_name(found.path).into(), image, reference: found.path.into() };
    Some((chip, tag.into_owned()))
}

/// What to replace in one part of the answer, in order. Tags count up to `whole`.
fn edits(markdown: &str, part: &Inline, whole: usize) -> Vec<(Range<usize>, String)> {
    if !part.lines.iter().any(|line| markdown[line.clone()].contains(TAG)) {
        return Vec::new();
    }
    let text = part.lines.iter().map(|line| &markdown[line.clone()]).collect::<Vec<_>>().join("\n");
    // The address of a reference can hold a tag.
    if text.starts_with('[') && text.contains("]:") {
        return Vec::new();
    }
    // Where each line begins in `text`.
    let starts = part.lines.iter().scan(0, |next, line| Some(std::mem::replace(next, *next + line.len() + 1)));
    let lines: Vec<_> = starts.zip(&part.lines).collect();
    let mut found = Vec::new();
    for (start, line) in lines.iter().filter(|(_, line)| line.start < whole) {
        let of_line = tags(&markdown[(*line).clone()]).into_iter();
        found.extend(of_line.map(|tag| start + tag.range.start..start + tag.range.end));
    }
    let drawn = drawable(&text, found);
    let mut edits = Vec::new();
    let mut before: Option<(&Range<usize>, bool)> = None;
    for (start, line) in lines {
        let of_line = drawn.iter().filter(|tag| (start..start + line.len()).contains(&tag.start));
        let mut done = start;
        let mut alone = !part.cell;
        let mut links = Vec::new();
        for tag in of_line {
            alone &= text[done..tag.start].trim().is_empty();
            done = tag.end;
            let link = format!("![]({ADDRESS}{})", utf8_percent_encode(&text[tag.clone()], NON_ALPHANUMERIC));
            links.push((line.start + tag.start - start..line.start + tag.end - start, link));
        }
        alone &= !links.is_empty() && text[done..start + line.len()].trim().is_empty();
        if let Some((line, was_alone)) = before
            && (alone || was_alone)
        {
            edits.extend(line_break(markdown, line));
        }
        edits.append(&mut links);
        before = Some((line, alone));
    }
    edits
}

/// Two spaces at the end of a line keep the next one apart. Without them markdown makes one paragraph of both.
fn line_break(markdown: &str, line: &Range<usize>) -> Option<(Range<usize>, String)> {
    let words = markdown[line.clone()].trim_end_matches([' ', '\t']);
    let escaped = words.len() - words.trim_end_matches('\\').len();
    escaped.is_multiple_of(2).then(|| (line.start + words.len()..line.end, "  ".into()))
}

/// The tags that markdown shows as pictures once they are links. The others stay text, so that the address of one is
/// never on the screen.
fn drawable(text: &str, mut tags: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let hidden = literals(text);
    tags.retain(|tag| !hidden.iter().any(|part| part.start < tag.start && tag.start < part.end));
    // A tag can hold a mark such as a backtick, which is gone from the text with it.
    loop {
        let mut out = String::with_capacity(text.len());
        let mut links = Vec::with_capacity(tags.len());
        let mut done = 0;
        for tag in &tags {
            out.push_str(&text[done..tag.start]);
            links.push(out.len());
            out.push_str("![](x)");
            done = tag.end;
        }
        out.push_str(&text[done..]);
        let hidden = literals(&out);
        let blocks = new_blocks(&out);
        let before = tags.len();
        let mut links = links.into_iter();
        tags.retain(|_| {
            let link = links.next().unwrap_or_default();
            !hidden.iter().any(|part| part.start < link && link < part.end)
                && !blocks.iter().any(|line| line.contains(&link))
        });
        if tags.len() == before {
            return tags;
        }
    }
}

struct Tag<'a> {
    range: Range<usize>,
    path: &'a str,
}

fn tags(line: &str) -> Vec<Tag<'_>> {
    let mut tags = Vec::new();
    // The end of the last tag.
    let mut from = 0;
    let mut at = 0;
    while let Some(found) = line[at..].find(TAG) {
        let start = at + found;
        match tag(line, from, start) {
            Some(tag) => {
                (at, from) = (tag.range.end, tag.range.end);
                tags.push(tag);
            }
            None => at = start + TAG.len(),
        }
    }
    tags
}

/// The tag at `start`. What lies before `from` belongs to another one.
fn tag(line: &str, from: usize, start: usize) -> Option<Tag<'_>> {
    let before = line[..start].chars().next_back();
    // A backslash would take the first character of the link.
    if before.is_some_and(|c| c.is_alphanumeric() && (start > from || from == 0) || c == '\\') {
        return None;
    }
    let value = line[start + TAG.len()..].trim_start_matches([' ', '\t']);
    let at = line.len() - value.len();
    if let Some(quote) = value.chars().next().filter(|c| QUOTES.contains(c)) {
        let (path, _) = value[1..].split_once(quote)?;
        return is_path(path).then(|| Tag { range: start..at + path.len() + 2, path });
    }
    let path = bare_path(value, before);
    if !is_path(path) {
        return None;
    }
    let mut range = start..at + path.len();
    // Quotes around the whole tag belong to it.
    if let Some(quote @ ('"' | '\'')) = before
        && start > from
        && line[range.end..].starts_with(quote)
        && !line[..start - 1].ends_with('\\')
    {
        range = start - 1..range.end + 1;
    }
    Some(Tag { range, path })
}

/// The path at the start of `value`. It can hold spaces when it has a known ending or the rest of the line for itself,
/// and else ends at the first one.
fn bare_path(value: &str, before: Option<char>) -> &str {
    let whole = &value[..value.find(TAG).unwrap_or(value.len())];
    for (at, _) in whole.match_indices('.') {
        let length = whole[at + 1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
        let end = at + 1 + length;
        let ending = whole[at + 1..end].to_ascii_lowercase();
        if (PICTURES.contains(&ending.as_str()) || FILES.contains(&ending.as_str())) && ends(&whole[end..]) {
            return &whole[..end];
        }
    }
    if whole.len() == value.len() && is_name_with_spaces(value) {
        return value.trim_end();
    }
    let mut path = whole.split(|c: char| c.is_whitespace() || "`\"<".contains(c)).next().unwrap_or_default();
    // Punctuation and brackets of the sentence around it.
    while let Some(last) = path.chars().next_back() {
        let open = match last {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            '>' => '<',
            '.' | ',' | ';' | ':' | '!' | '?' | '*' | '…' | '。' | '、' => last,
            '_' | '\'' | '~' if before == Some(last) => last,
            _ => break,
        };
        if open != last && path.matches(open).count() >= path.matches(last).count() {
            break;
        }
        path = &path[..path.len() - last.len_utf8()];
    }
    path
}

/// Whether the rest of a line looks like one name, such as `/tmp/report 1.parquet`, and not like a path in a sentence.
fn is_name_with_spaces(rest: &str) -> bool {
    let rest = rest.trim_end();
    let Some((first, more)) = rest.split_once(' ') else { return false };
    let ends_with_name = |words: &str| {
        words.rsplit_once('.').is_some_and(|(name, ending)| {
            name.ends_with(|c: char| !c.is_whitespace() && c != '/')
                && (1..=10).contains(&ending.len())
                && ending.bytes().all(|b| b.is_ascii_alphanumeric())
                && ending.bytes().any(|b| b.is_ascii_alphabetic())
        })
    };
    ends_with_name(rest)
        && !ends_with_name(first)
        && !first.ends_with(['.', ',', ';', ':', '!', '?'])
        && !more.contains("://")
        && !more.split(' ').any(|word| word.starts_with('/'))
        && !rest.contains(|c: char| c.is_control() || "`\"<".contains(c))
}

/// A path can end before `rest`. A Korean particle can follow it without a space.
fn ends(rest: &str) -> bool {
    let mut rest = rest.trim_start_matches(['.', '!', '?']).chars();
    match rest.next() {
        None => true,
        // Emphasis around the tag, or a name that goes on.
        Some('_') => !rest.next().is_some_and(char::is_alphanumeric),
        Some(c) if c.is_whitespace() || !c.is_ascii() => true,
        Some(c) => "`\"'*,;:)]}|<>~".contains(c),
    }
}

/// An absolute path that names a file. `//host` and `\\host` would make the server ask another one.
fn is_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let rest = match bytes {
        [b'/', ..] => &path[1..],
        [b'~', b'/', ..] => &path[2..],
        [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic() => &path[3..],
        _ => return false,
    };
    let name = rest.rsplit(['/', '\\']).next().unwrap_or_default();
    !rest.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '\\')
        && !path.contains(char::is_control)
        && !name.trim_matches(['.', ' ']).is_empty()
}

fn ending(path: &str) -> Option<String> {
    file_name(path).rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase())
}

/// An unfinished line that is a tag so far.
fn may_begin(line: &str) -> bool {
    let quoted = line.strip_prefix(['"', '\'']).filter(|rest| rest.starts_with(TAG));
    let line = quoted.unwrap_or(line);
    let Some(value) = line.strip_prefix(TAG) else { return !line.is_empty() && TAG.starts_with(line) };
    let value = value.trim_start_matches([' ', '\t']);
    match value.as_bytes() {
        [] | [b'/' | b'~'] | [b'~', b'/', ..] | [b'`' | b'"' | b'\'', ..] => true,
        [b'/', next, ..] => *next != b'/',
        [drive, rest @ ..] => drive.is_ascii_alphabetic() && matches!(rest, [] | [b':'] | [b':', b'/' | b'\\', ..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer with `<tag>` where the window draws one, so that the rest can be read. Marks the line breaks.
    fn shown(markdown: &str, streaming: bool) -> String {
        let out = with_media(markdown, streaming);
        let mut parts = out.split("![](hermes-media:");
        let mut text = parts.next().unwrap().to_owned();
        for part in parts {
            let (address, rest) = part.split_once(')').unwrap();
            let (_, tag) = media(&format!("hermes-media:{address}")).expect(address);
            text += &format!("<{tag}>{rest}");
        }
        text.replace("  \n", "~\n")
    }

    fn whole(markdown: &str) -> String {
        shown(markdown, false)
    }

    /// The path of the only tag, and whether it is a picture.
    fn path(markdown: &str) -> Option<(String, bool)> {
        let out = with_media(markdown, false).into_owned();
        let (address, _) = out.split_once("![](")?.1.split_once(')')?;
        let (chip, tag) = media(address)?;
        assert!(markdown.contains(&tag), "{tag:?} is not what the agent wrote");
        Some((chip.reference, chip.image))
    }

    fn file(path: &str) -> Option<(String, bool)> {
        Some((path.into(), false))
    }

    fn picture(path: &str) -> Option<(String, bool)> {
        Some((path.into(), true))
    }

    #[test]
    fn a_tag_names_a_file_by_its_whole_path() {
        assert_eq!(path("MEDIA:/tmp/a.png"), picture("/tmp/a.png"));
        assert_eq!(path("see MEDIA: /tmp/a.pdf."), file("/tmp/a.pdf"));
        assert_eq!(path("MEDIA:~/그림/차트.PNG"), picture("~/그림/차트.PNG"));
        assert_eq!(path(r"MEDIA:C:\Users\a\b c.pdf"), file(r"C:\Users\a\b c.pdf"));
        assert_eq!(path("MEDIA:D:/a/b.tiff"), picture("D:/a/b.tiff"));
        assert_eq!(path("MEDIA:/tmp/a.svg"), file("/tmp/a.svg"), "the window cannot draw it");
        assert_eq!(path("MEDIA:/tmp/반도체 3분기 요약 (최종).pdf"), file("/tmp/반도체 3분기 요약 (최종).pdf"));
        assert_eq!(path("MEDIA:/tmp/a.tar.gz"), file("/tmp/a.tar.gz"));
        assert_eq!(path("MEDIA:/tmp/v1.2 b.csv!"), file("/tmp/v1.2 b.csv"));
        assert_eq!(path("(MEDIA:/tmp/a_*b[1]~#%&'|.md)"), file("/tmp/a_*b[1]~#%&'|.md"));
        assert_eq!(path("MEDIA:/tmp/차트.png를 봐"), picture("/tmp/차트.png"), "a Korean particle");
        assert_eq!(path("**MEDIA:/tmp/a.png**"), picture("/tmp/a.png"));
        assert_eq!(path("MEDIA:/tmp/a.png<br>"), picture("/tmp/a.png"));
    }

    #[test]
    fn quotes_take_any_name() {
        assert_eq!(path("MEDIA:`/a b.pdf`"), file("/a b.pdf"));
        assert_eq!(path("MEDIA:\"/a b.xyz\" x"), file("/a b.xyz"));
        assert_eq!(path("MEDIA:'/tmp/stop!.md.'"), file("/tmp/stop!.md."));
        assert_eq!(path("\"MEDIA:/tmp/a b.png\""), picture("/tmp/a b.png"));
        assert_eq!(whole("say \"MEDIA:/tmp/a.png\"."), "say <\"MEDIA:/tmp/a.png\">.");
        assert_eq!(path("MEDIA:`/a b.pdf"), None);
    }

    #[test]
    fn an_unknown_ending_ends_at_the_first_space() {
        assert_eq!(path("MEDIA:/tmp/Makefile and more"), file("/tmp/Makefile"));
        assert_eq!(path("(see MEDIA:/tmp/data.parquet)."), file("/tmp/data.parquet"));
        assert_eq!(path("**MEDIA:/tmp/LICENSE**"), file("/tmp/LICENSE"));
        assert_eq!(path("MEDIA:/tmp/f(x)"), file("/tmp/f(x)"));
        assert_eq!(path("MEDIA:/tmp/a MEDIA:/tmp/b.png").unwrap().0, "/tmp/a");
    }

    #[test]
    fn a_name_with_spaces_and_an_unknown_ending_takes_the_rest_of_the_line() {
        assert_eq!(path("MEDIA:/tmp/보고서 1.parquet"), file("/tmp/보고서 1.parquet"));
        assert_eq!(path("- 표: MEDIA:/tmp/v1.2 b.parquet  "), file("/tmp/v1.2 b.parquet"));
        assert_eq!(whole("a\nMEDIA:/tmp/a b.7zz\nc"), "a~\n<MEDIA:/tmp/a b.7zz>~\nc");
        assert_eq!(path("| MEDIA:/tmp/a b.xyz | c |\n|---|---|"), file("/tmp/a b.xyz"));
        for (text, path_there) in [
            // A known ending came first.
            ("MEDIA:/tmp/a b.pdf and main.rs", "/tmp/a b.pdf"),
            // The first word is a whole name already.
            ("MEDIA:/tmp/data.parquet and main.rs", "/tmp/data.parquet"),
            ("MEDIA:/tmp/Makefile and more.", "/tmp/Makefile"),
            ("MEDIA:/tmp/Makefile costs 1.50", "/tmp/Makefile"),
            ("MEDIA:/tmp/LICENSE. See main.rs", "/tmp/LICENSE"),
            ("MEDIA:/tmp/LICENSE, main.rs", "/tmp/LICENSE"),
            ("MEDIA:/tmp/Makefile and /tmp/main.rs", "/tmp/Makefile"),
            ("MEDIA:/tmp/Makefile from https://example.com", "/tmp/Makefile"),
            ("MEDIA:/tmp/Makefile and `main.rs", "/tmp/Makefile"),
            ("MEDIA:/tmp/Makefile and .env", "/tmp/Makefile"),
            ("MEDIA:/tmp/Makefile and a.muchtoolong", "/tmp/Makefile"),
        ] {
            assert_eq!(path(text), file(path_there), "{text}");
        }
        assert_eq!(whole("MEDIA:/tmp/a MEDIA:/tmp/b c.xyz"), "<MEDIA:/tmp/a> <MEDIA:/tmp/b c.xyz>");
    }

    #[test]
    fn an_underscore_can_go_on_with_the_name() {
        assert_eq!(path("MEDIA:/tmp/report.pdf_final.pdf"), file("/tmp/report.pdf_final.pdf"));
        assert_eq!(path("MEDIA:/tmp/차트.png_최종 2.png"), picture("/tmp/차트.png_최종 2.png"));
        assert_eq!(path("_MEDIA:/tmp/a.png_"), picture("/tmp/a.png"));
        assert_eq!(path("__MEDIA:/tmp/a.png__ b"), picture("/tmp/a.png"));
    }

    #[test]
    fn other_words_are_no_tag() {
        for text in [
            "MEDIA:a.png",
            "MEDIA:./a.png",
            "MEDIA:docs/a.png",
            "MEDIA:https://example.com/a.png",
            "MEDIA://host/a.png",
            r"MEDIA:\\host\a.png",
            "MEDIA:/",
            "MEDIA:/tmp/",
            "MEDIA:/...",
            "MEDIA: ",
            "media:/tmp/a.png",
            "MULTIMEDIA:/tmp/a.png",
            "한MEDIA:/tmp/a.png",
            r"\MEDIA:/tmp/a.png",
            "https://example.com/?x=/MEDIA:/tmp/a.png",
        ] {
            assert_eq!(with_media(text, false), text);
        }
        assert!(matches!(with_media("no tag", true), Cow::Borrowed(_)));
        for address in ["", "hermes-media:", "hermes-media:x", "hermes-media:MEDIA%3A%2Fa.png%20x", "http://a/b.png"] {
            assert_eq!(media(address), None);
        }
    }

    #[test]
    fn a_tag_stays_where_it_was_written() {
        assert_eq!(
            whole("앞 글\nMEDIA:/a.png\n뒤 글\n\n- MEDIA:/b c.pdf\n- 둘 MEDIA:/d.png 셋\n"),
            "앞 글~\n<MEDIA:/a.png>~\n뒤 글\n\n- <MEDIA:/b c.pdf>\n- 둘 <MEDIA:/d.png> 셋\n"
        );
        assert_eq!(whole("MEDIA:/a.png MEDIA:/b.png\nx"), "<MEDIA:/a.png> <MEDIA:/b.png>~\nx");
        assert_eq!(whole("a\r\nMEDIA:/a.png\r\nb"), "a  \r\n<MEDIA:/a.png>  \r\nb");
        assert_eq!(whole("a\\\nMEDIA:/a.png"), "a\\\n<MEDIA:/a.png>", "the line has a break already");
        assert_eq!(whole("a \nMEDIA:/a.png  \nb"), "a~\n<MEDIA:/a.png>~\nb");
        assert_eq!(whole("# MEDIA:/a.png\nb"), "# <MEDIA:/a.png>\nb");
        assert_eq!(whole("MEDIA:/a.png\n\nb"), "<MEDIA:/a.png>\n\nb");
    }

    #[test]
    fn a_line_of_its_own_stays_in_its_list_quote_or_table() {
        assert_eq!(whole("- a\n  MEDIA:/a.png\n  b\n"), "- a~\n  <MEDIA:/a.png>~\n  b\n");
        assert_eq!(whole("> a\n> MEDIA:/a.png\n> b"), "> a~\n> <MEDIA:/a.png>~\n> b");
        assert_eq!(whole("1. > MEDIA:/a.png\n   > b"), "1. > <MEDIA:/a.png>~\n   > b");
        let table = "| a | b |\n|---|---|\n| MEDIA:/a.png | `MEDIA:/b.png` |\n| ` | MEDIA:/c.png |\n";
        assert_eq!(
            whole(table),
            table.replace("MEDIA:/a.png", "<MEDIA:/a.png>").replace("MEDIA:/c.png", "<MEDIA:/c.png>")
        );
        assert_eq!(whole("a|b\n-|-\nMEDIA:/a.png\nMEDIA:/b.png"), "a|b\n-|-\n<MEDIA:/a.png>\n<MEDIA:/b.png>");
    }

    #[test]
    fn code_stays_text() {
        for text in [
            "```\nMEDIA:/a.png\n```",
            "```\nMEDIA:/a.png",
            "````md\n```\nMEDIA:/a.png\n```\nMEDIA:/b.png\n````",
            "~~~\n```\nMEDIA:/a.png\n~~~",
            "- a\n  ```\n  MEDIA:/a.png\n  ```",
            "> ```\n> MEDIA:/a.png\n> ```",
            "   ```\n   MEDIA:/a.png\n   ```",
            "a\n\n    MEDIA:/a.png",
            "\tMEDIA:/a.png",
            "`MEDIA:/a.png`",
            "``a ` MEDIA:/a.png``",
            "$$\nMEDIA:/a.png\n$$",
            "$a MEDIA:/a.png$",
            "<div>\nMEDIA:/a.png\n</div>",
            "<!-- MEDIA:/a.png -->",
            "a <b title=\"MEDIA:/a.png\">b</b>",
            "[a](MEDIA:/a.png)",
            "[a](MEDIA:/a b.png)",
            "[a](<MEDIA:/a b.png>)",
            "[a](/b \"MEDIA:/a.png\")",
            "[MEDIA:/a.png](MEDIA:/a.png)",
            "![MEDIA:/a.png](/b)",
            "[a]: MEDIA:/a.png",
            "<MEDIA:/a.png>",
        ] {
            assert_eq!(with_media(text, false), text);
            for (end, _) in text.char_indices() {
                assert!(!with_media(&text[..end], true).contains(ADDRESS), "{:?}", &text[..end]);
            }
        }
        for table in ["- a\n  |-|\n", "> a\n> |-|\n"] {
            let text = format!("{table}MEDIA:/a.png\n    - MEDIA:/b.png");
            let shown = format!("{table}<MEDIA:/a.png>\n    - MEDIA:/b.png");
            assert_eq!(whole(&text), shown, "code after a table that a line without its marks ended");
        }
        let table_no_more = "> a\n> |-|\n.`- a|b\n  -|-\nMEDIA:/b.png`";
        assert_eq!(with_media(table_no_more, false), table_no_more);
        let over_lines = "a `b\nMEDIA:/a.png\nc` d";
        assert_eq!(with_media(over_lines, false), over_lines);
        assert_eq!(whole("```\na\n```\nMEDIA:/a.png"), "```\na\n```\n<MEDIA:/a.png>");
        assert_eq!(whole("- ```\n  a\n\nMEDIA:/a.png"), "- ```\n  a\n\n<MEDIA:/a.png>");
        assert_eq!(whole("`a` MEDIA:/a.png `b"), "`a` <MEDIA:/a.png> `b");
        assert_eq!(whole("[a](/b) MEDIA:/a.png"), "[a](/b) <MEDIA:/a.png>");
        assert_eq!(whole("비용은 $5 MEDIA:/a.png"), "비용은 $5 <MEDIA:/a.png>");
    }

    #[test]
    fn a_text_that_the_parser_gives_up_on_stays_as_it_is() {
        // The window shows the source of such a text, with all addresses in it.
        for text in [
            "MEDIA:/a.png\n===\n---\nb\n===",
            "[a]:.\n-\nMEDIA:/a.png\n-",
            "MEDIA:/a.png\n\n- a\n  |-|\n>   `",
            "MEDIA:/a.png\n\n|a|\n|-|\n>  $",
        ] {
            assert_eq!(with_media(text, false), text);
        }
        assert_eq!(whole("MEDIA:/a.png\n===\nb"), "<MEDIA:/a.png>\n===\nb");
    }

    #[test]
    fn nothing_is_asked_for_before_its_line_ends() {
        let text =
            "앞\nMEDIA:/a b.png\n- MEDIA:\"/c d.pdf\"\n그리고 MEDIA:/e.png 끝\n```\nMEDIA:/f.png\n```\n> MEDIA:/g.png";
        for (end, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let part = &text[..end];
            let out = shown(part, true);
            let last = part.rsplit('\n').next().unwrap();
            let line = out.rsplit('\n').next().unwrap();
            assert!(!line.contains("<MEDIA"), "{part:?}");
            if !part.contains("```") && ["ME", "MEDIA:/a", "- MEDIA:\"/c", "> MEDIA:/g"].contains(&last) {
                assert_eq!(line, "", "a raw path would flash");
            }
            // What came whole is there.
            assert_eq!(out.matches("<MEDIA").count(), whole(&part[..end - last.len()]).matches("<MEDIA").count());
        }
        assert_eq!(shown("a MEDIA:/a.png", true), "a MEDIA:/a.png");
        assert_eq!(shown("a MEDIA:/a.png", false), "a <MEDIA:/a.png>");
        assert_eq!(shown("a\nMEDIA:/a.png", false), "a~\n<MEDIA:/a.png>");
        assert_eq!(shown("a\nMEDIA: is a word", true), "a\nMEDIA: is a word");
        assert_eq!(shown("a\nMy", true), "a\nMy");
        assert_eq!(shown("```\nMED", true), "```\nMED");
    }
}
