//! Formulas in answers: `$x$` in a line and `$$x$$` on its own.
//!
//! The markdown parser of the window pairs any two dollar signs, also those of two prices. So the pairs are chosen here:
//! a formula reaches the parser in a form that nothing in it can break, and every other dollar sign is escaped.

use super::markdown::{Inline, inlines, literals};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::borrow::Cow;
use std::ops::Range;

/// How the content of a formula begins that was chosen here: one in a line, and one on its own.
const IN_LINE: &str = "m:";
const OWN: &str = "M:";

/// Tells whether the window can draw a formula: its TeX, and whether it stands on its own.
type Draws<'a> = dyn FnMut(&str, bool) -> bool + 'a;

/// The answer with its formulas in the form that [`formula`] understands. One that `draws` refuses stays as the agent
/// wrote it. While the answer is `streaming`, more can follow that decides what a dollar sign means.
pub fn with_math<'a>(markdown: &'a str, streaming: bool, draws: &mut Draws) -> Cow<'a, str> {
    if !markdown.contains('$') {
        return markdown.into();
    }
    let (changed, chosen) = with_blocks(markdown, streaming, draws);
    let mut edits =
        inlines(&changed).iter().flat_map(|part| edits(&changed, part, &chosen, streaming, draws)).collect::<Vec<_>>();
    // Without the marks of a formula the text around it can mean something else, such as the start of code. And a line
    // behind a table belongs to it only when the dollar sign at its start is escaped.
    while !edits.is_empty() {
        let (text, places) = replace(&changed, &edits);
        let mut good = true;
        let mut read = are_read(&text, &places).into_iter();
        edits.retain_mut(|(range, new)| {
            if read.next().unwrap_or_default() {
                return true;
            }
            good = false;
            let formula = new.starts_with('$');
            *new = literal(&changed[range.clone()]);
            formula
        });
        if good {
            let moved = |place: &Range<usize>| {
                let before = edits.partition_point(|(range, _)| range.end <= place.start);
                let start =
                    before.checked_sub(1).map_or(place.start, |ix| places[ix].end + place.start - edits[ix].0.end);
                start..start + place.len()
            };
            let mut all = chosen.iter().map(moved).chain(places.iter().cloned()).collect::<Vec<_>>();
            all.sort_unstable_by_key(|place| place.start);
            return if is_settled(&text, &all) { text.into() } else { markdown.into() };
        }
    }
    changed
}

/// Whether the parser reads all of these places, and finds no other dollar sign: one that was code before would take the
/// first one of a formula for its partner.
fn is_settled(text: &str, places: &[Range<usize>]) -> bool {
    let parts = inlines(text);
    let alone = |part: &Inline| !edits(text, part, places, false, &mut |_, _| false).is_empty();
    !parts.iter().any(alone) && are_read(text, places).into_iter().all(|read| read)
}

/// The TeX behind the content of a formula of [`with_math`], and whether it stands on its own.
pub fn formula(content: &str) -> Option<(String, bool)> {
    let own = content.starts_with(OWN);
    let tex = content.strip_prefix(if own { OWN } else { IN_LINE })?;
    Some((percent_decode_str(tex).decode_utf8().ok()?.into_owned(), own))
}

fn chosen(tex: &str, own: bool) -> String {
    format!("${}{}$", if own { OWN } else { IN_LINE }, utf8_percent_encode(tex, NON_ALPHANUMERIC))
}

/// Markdown that shows exactly this text.
fn literal(text: &str) -> String {
    // A backslash does not keep a backtick from ending code that began before.
    if text.contains('`') {
        let marks = run(text);
        return format!("{0}{1}{0}", "\\$".repeat(marks), &text[marks..text.len() - marks]);
    }
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(if c == '\n' { ' ' } else { c });
    }
    out
}

type Edit = (Range<usize>, String);

/// The text after the edits, and where each of them went.
fn replace(text: &str, edits: &[Edit]) -> (String, Vec<Range<usize>>) {
    let mut out = String::with_capacity(text.len() * 2);
    let mut places = Vec::with_capacity(edits.len());
    let mut done = 0;
    for (range, new) in edits {
        out.push_str(&text[done..range.start]);
        places.push(out.len()..out.len() + new.len());
        out.push_str(new);
        done = range.end;
    }
    out.push_str(&text[done..]);
    (out, places)
}

/// Whether the parser looks for formulas at these places, which are in order.
fn are_read(text: &str, places: &[Range<usize>]) -> Vec<bool> {
    let mut read = vec![false; places.len()];
    for part in inlines(text) {
        let mut hidden_here = None;
        for (ix, line) in part.lines.iter().enumerate() {
            let first = places.partition_point(|place| place.start < line.start);
            for (place, read) in places[first..].iter().zip(&mut read[first..]).take_while(|(p, _)| p.end <= line.end) {
                let (starts, hidden) = hidden_here.get_or_insert_with(|| {
                    let (words, starts) = words(text, &part);
                    (starts, hidden(&words))
                });
                let at = starts[ix] + place.start - line.start;
                *read = hidden.as_ref().is_some_and(|hidden| !hidden.iter().any(|range| range.contains(&at)));
            }
        }
    }
    read
}

/// A line that begins with `$$` starts a formula for the parser, which then ends only at a line with nothing else than
/// `$$`. Agents also put the end behind the last words, or forget it, and the rest of the answer would be lost in the
/// formula. The result has such formulas in their chosen form and tells where they are.
fn with_blocks<'a>(markdown: &'a str, streaming: bool, draws: &mut Draws) -> (Cow<'a, str>, Vec<Range<usize>>) {
    let mut edits = blocks(markdown, streaming, draws);
    // What is written in code is no formula.
    while !edits.is_empty() {
        let (text, places) = replace(markdown, &edits);
        let mut good = are_read(&text, &places).into_iter();
        let before = edits.len();
        edits.retain(|_| good.next().unwrap_or_default());
        if edits.len() == before {
            return (text.into(), places);
        }
    }
    (markdown.into(), Vec::new())
}

fn blocks(markdown: &str, streaming: bool, draws: &mut Draws) -> Vec<Edit> {
    /// Without the marks of lists and quotes, and without the white space around it.
    fn bare(line: &str) -> &str {
        let line = line.trim_start_matches([' ', '\t', '>']);
        let mark = line.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['-', '*', '+', '.', ')']);
        if mark.starts_with([' ', '\t']) { mark.trim() } else { line.trim() }
    }
    let blank = |tex: &str| tex.trim_matches([' ', '\t', '\r', '\n', '>']).is_empty();
    let mut edits = Vec::new();
    let mut lines = markdown.split_inclusive('\n').scan(0, |next, line| {
        let start = std::mem::replace(next, *next + line.len());
        Some((start, line))
    });
    while let Some((start, line)) = lines.next() {
        let Some(first) = bare(line).strip_prefix("$$").filter(|first| !first.contains('$')) else { continue };
        let open = start + line.find("$$").unwrap_or_default();
        let mut last = None;
        let mut paragraph = true;
        let mut rest = lines.clone();
        for (start, line) in rest.by_ref() {
            let words = bare(line);
            paragraph &= !words.is_empty() && !words.starts_with("```") && !words.starts_with("~~~");
            if let Some(found) = line.find("$$") {
                last = Some((start + found + 2, words.bytes().all(|b| b == b'$')));
                break;
            }
        }
        match last {
            Some((_, true)) if first.is_empty() => lines = rest,
            Some((end, _))
                if paragraph && !markdown[end..].starts_with('$') && !blank(&markdown[open + 2..end - 2]) =>
            {
                let quote = line.trim_start().starts_with('>');
                let mut tex = String::new();
                for line in markdown[open + 2..end - 2].split_inclusive('\n') {
                    let inner = line.trim_start().strip_prefix('>').filter(|_| quote && !tex.is_empty());
                    tex.push_str(inner.unwrap_or(line));
                }
                let new = if draws(&tex, true) { chosen(&tex, true) } else { literal(&format!("$${tex}$$")) };
                edits.push((open..end, new));
                lines = rest;
            }
            _ if !streaming => edits.push((open..open + 2, "\\$\\$".into())),
            _ => {}
        }
    }
    edits
}

/// The text of a part as one, and where each of its lines begins in it.
fn words(markdown: &str, part: &Inline) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut starts = Vec::with_capacity(part.lines.len());
    for line in &part.lines {
        if !starts.is_empty() {
            text.push('\n');
        }
        starts.push(text.len());
        text.push_str(&markdown[line.clone()]);
    }
    (text, starts)
}

/// Code, HTML and links, found as if there were no formulas. `None`: how the parser reads the dollar signs is not known.
fn hidden(text: &str) -> Option<Vec<Range<usize>>> {
    // The address of a reference.
    if text.starts_with('[') && text.contains("]:") {
        return None;
    }
    let hidden = literals(&text.replace('$', "~"));
    let known =
        |range: &Range<usize>| text[range.clone()].starts_with(['`', '<']) || !text[range.clone()].contains('$');
    hidden.iter().all(known).then_some(hidden)
}

fn edits(
    markdown: &str,
    part: &Inline,
    chosen_before: &[Range<usize>],
    streaming: bool,
    draws: &mut Draws,
) -> Vec<Edit> {
    if !part.lines.iter().any(|line| markdown[line.clone()].contains('$')) {
        return Vec::new();
    }
    let (text, starts) = words(markdown, part);
    let place = |at: usize| {
        let ix = starts.partition_point(|start| *start <= at) - 1;
        part.lines[ix].start + at - starts[ix]
    };
    let Some(mut hidden) = hidden(&text) else { return Vec::new() };
    let mut before = Vec::new();
    let first = chosen_before.partition_point(|range| part.lines.first().is_some_and(|line| range.start < line.start));
    for range in &chosen_before[first..] {
        if part.lines.last().is_none_or(|line| range.start >= line.end) {
            break;
        }
        let Some(ix) = part.lines.iter().position(|line| line.contains(&range.start)) else { continue };
        let start = starts[ix] + range.start - part.lines[ix].start;
        hidden.push(start..start + range.len());
        before.push(start);
    }
    let mut edits = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find('$') {
        let start = at + found;
        if let Some(range) = hidden.iter().find(|range| range.contains(&start)) {
            at = range.end;
            continue;
        }
        if escaped(&text, start) {
            at = start + 1;
            continue;
        }
        let length = run(&text[start..]);
        let words = &text[..before.iter().copied().find(|next| *next > start).unwrap_or(text.len())];
        let end = match length {
            // `$AAPL/$` can go on with `TSLA`.
            1 => end_in_line(words, start, &hidden).filter(|end| !streaming || place(end - 1) + 1 < markdown.len()),
            2 => end_of_own(words, start, &hidden),
            _ => None,
        };
        at = end.unwrap_or(start + length);
        let new = match end {
            Some(end) => {
                let tex = &text[start + length..end - length];
                // A cell cannot hold a bare `|`.
                let tex = if part.cell { tex.replace("\\|", "|") } else { tex.to_owned() };
                if draws(&tex, length == 2) { chosen(&tex, length == 2) } else { literal(&text[start..end]) }
            }
            None => "\\$".repeat(length),
        };
        edits.push((place(start)..place(at - 1) + 1, new));
    }
    edits
}

fn run(text: &str) -> usize {
    text.bytes().take_while(|b| *b == b'$').count()
}

fn escaped(text: &str, at: usize) -> bool {
    !(text[..at].len() - text[..at].trim_end_matches('\\').len()).is_multiple_of(2)
}

/// The end of the formula in a line that the dollar sign at `start` begins, if it is no price.
fn end_in_line(text: &str, start: usize, hidden: &[Range<usize>]) -> Option<usize> {
    if text[..start].ends_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut close = start + 1;
    loop {
        close += text[close..].find(['$', '\n'])?;
        if text[close..].starts_with('\n') {
            return None;
        } else if !escaped(text, close) {
            break;
        }
        close += 1;
    }
    let tex = &text[start + 1..close];
    let next = text[close + 1..].chars().next();
    let edges = !tex.is_empty() && !tex.starts_with(char::is_whitespace) && !tex.ends_with(char::is_whitespace);
    if !edges || next.is_some_and(|c| c == '$' || c.is_numeric()) || hidden.iter().any(|range| range.contains(&close)) {
        return None;
    }
    // `$AAPL/$TSLA`
    if next.is_some_and(char::is_alphabetic) && !ends_well(tex) {
        return None;
    }
    is_math(tex).then_some(close + 1)
}

/// Whether the last sign can be that of a formula. What stands between two prices or names is something else.
fn ends_well(tex: &str) -> bool {
    let power = |sign| tex.strip_suffix(sign).is_some_and(|tex| tex.ends_with(['^', '_']));
    tex.ends_with(|c: char| c.is_alphanumeric() || ")]}'!*".contains(c))
        || tex.ends_with('|') && tex.matches('|').count().is_multiple_of(2)
        || power('+')
        || power('-')
}

/// Words that begin with a number are only a formula when they look like one.
fn is_math(tex: &str) -> bool {
    const OPERATORS: &str = "+-*/×·÷−±";
    const RELATIONS: &str = "=<>≤≥≠≈";
    let number = tex.trim_start_matches(['+', '-', '.']);
    if !number.starts_with(|c: char| c.is_ascii_digit()) || tex.contains(['\\', '^', '_']) {
        return true;
    }
    let sign = |c: char| OPERATORS.contains(c) || RELATIONS.contains(c) || ('Α'..='ω').contains(&c);
    if !tex.chars().all(|c| c.is_ascii() && c != '~' || sign(c)) || !ends_well(tex) {
        return false;
    }
    let operand = |rest: &str| rest.trim_start().starts_with(|c: char| c.is_alphanumeric() || c == '(');
    !tex.contains(' ')
        || tex.contains(|c| RELATIONS.contains(c))
        || tex.char_indices().any(|(at, c)| at > 0 && OPERATORS.contains(c) && operand(&tex[at + c.len_utf8()..]))
}

/// The end of the formula that the two dollar signs at `start` begin.
fn end_of_own(text: &str, start: usize, hidden: &[Range<usize>]) -> Option<usize> {
    let mut at = start + 2;
    loop {
        at += text[at..].find('$')?;
        let length = run(&text[at..]);
        if length == 2 && !escaped(text, at) && !hidden.iter().any(|range| range.contains(&at)) {
            return (!text[start + 2..at].trim().is_empty()).then_some(at + 2);
        }
        at += length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the window gets, with `⟨x⟩` for a formula in a line and `⟪x⟫` for one on its own.
    fn read(markdown: &str, streaming: bool) -> String {
        let text = with_math(markdown, streaming, &mut |tex, _| !tex.contains("bad"));
        let mut out = String::new();
        let mut rest = &*text;
        while let Some(start) = rest.find('$') {
            let found = rest[start + 1..].split_once('$').and_then(|(content, _)| Some((content, formula(content)?)));
            let end = match found.filter(|_| !escaped(rest, start)) {
                Some((content, (tex, own))) => {
                    out.push_str(&rest[..start]);
                    out.push_str(&if own { format!("⟪{tex}⟫") } else { format!("⟨{tex}⟩") });
                    start + content.len() + 2
                }
                None => {
                    out.push_str(&rest[..=start]);
                    start + 1
                }
            };
            rest = &rest[end..];
        }
        out + rest
    }

    fn check(cases: &[(&str, &str)]) {
        for (markdown, expected) in cases {
            assert_eq!(read(markdown, false), *expected, "{markdown:?}");
        }
    }

    #[test]
    fn formulas_in_a_line() {
        check(&[
            ("질량은 $E = mc^2$ 이다.", "질량은 ⟨E = mc^2⟩ 이다."),
            ("값은$x$이다", "값은⟨x⟩이다"),
            ("**$x$**, ($y$) and $z$.", "**⟨x⟩**, (⟨y⟩) and ⟨z⟩."),
            ("the $n$th term, $k$-means", "the ⟨n⟩th term, ⟨k⟩-means"),
            ("$5$ and $2x$ and $-1.5$", "⟨5⟩ and ⟨2x⟩ and ⟨-1.5⟩"),
            ("$2 + 3$, $100 \\times 환율$, $3 < x$", "⟨2 + 3⟩, ⟨100 \\times 환율⟩, ⟨3 < x⟩"),
            ("$수익률 = \\frac{이익}{매출}$", "⟨수익률 = \\frac{이익}{매출}⟩"),
            ("$\\$100 \\times 1.05 = \\$105$", "⟨\\$100 \\times 1.05 = \\$105⟩"),
            ("$a_1$ *b* $c_2$ `d`", "⟨a_1⟩ *b* ⟨c_2⟩ `d`"),
            ("# $x$\n\n- $y$\n\n> $z$", "# ⟨x⟩\n\n- ⟨y⟩\n\n> ⟨z⟩"),
            ("$f[x](y)$ and $a<b c>d$", "⟨f[x](y)⟩ and ⟨a<b c>d⟩"),
            ("\\\\$x$", "\\\\⟨x⟩"),
            ("$2πr$, $2 × 3 = 6$, $3 ≤ x$", "⟨2πr⟩, ⟨2 × 3 = 6⟩, ⟨3 ≤ x⟩"),
            ("$|x|$는 $x^*$와 $n!$, $f'$가 $x^+$로", "⟨|x|⟩는 ⟨x^*⟩와 ⟨n!⟩, ⟨f'⟩가 ⟨x^+⟩로"),
        ]);
    }

    #[test]
    fn money_stays_text() {
        check(&[
            ("$5에서 $10", "\\$5에서 \\$10"),
            ("$5 and $10", "\\$5 and \\$10"),
            ("costs $5-$10, $1,000~$2,000, $5/$6", "costs \\$5-\\$10, \\$1,000~\\$2,000, \\$5/\\$6"),
            ("US$5에서 US$10", "US\\$5에서 US\\$10"),
            ("$5 to 10$", "\\$5 to 10\\$"),
            ("$5이면 10$", "\\$5이면 10\\$"),
            ("5$, 10$", "5\\$, 10\\$"),
            ("$100 million (=$80)", "\\$100 million (=\\$80)"),
            ("$5 *and* [fees](https://example.org) $10", "\\$5 *and* [fees](https://example.org) \\$10"),
            ("$AAPL/$TSLA, $AAPL and $TSLA", "\\$AAPL/\\$TSLA, \\$AAPL and \\$TSLA"),
            ("only $5", "only \\$5"),
            ("$NVDA(+3%)·$AMD(+2%)가 올랐다", "\\$NVDA(+3%)·\\$AMD(+2%)가 올랐다"),
            ("$NVDA·$AMD, $NVDA|$AMD, $NVDA→$AMD", "\\$NVDA·\\$AMD, \\$NVDA|\\$AMD, \\$NVDA→\\$AMD"),
            ("$0.50-$.75.", "\\$0.50-\\$.75."),
            ("$5~10$, $5 · 10달러$", "\\$5~10\\$, \\$5 · 10달러\\$"),
            ("$$ and $$$ a $$$", "\\$\\$ and \\$\\$\\$ a \\$\\$\\$"),
            ("| a | b |\n|---|---|\n| $5 | $10 |", "| a | b |\n|---|---|\n| \\$5 | \\$10 |"),
        ]);
    }

    #[test]
    fn money_and_formulas_together() {
        check(&[
            ("가격은 $5이고 $x$는 변수", "가격은 \\$5이고 ⟨x⟩는 변수"),
            ("주가는 US$5, 수익률은 $r_t$야", "주가는 US\\$5, 수익률은 ⟨r_t⟩야"),
            ("\\$5 and $x$", "\\$5 and ⟨x⟩"),
            ("\\$$x$", "\\$⟨x⟩"),
            ("$x$2 and $ x$ and $x $", "\\$x\\$2 and \\$ x\\$ and \\$x \\$"),
        ]);
    }

    #[test]
    fn code_and_addresses_stay_as_they_are() {
        for text in [
            "`$x$` and ``$y$``",
            "```\n$x$ $$y$$\n```",
            "~~~sh\necho $HOME $PATH\n~~~",
            "- a\n\n  ```\n  $x$\n  ```",
            "a\n\n    $x$ $5\n",
            "[a](https://example.org/$x$)",
            "[a]: https://example.org/$x$",
            "https://example.org/$x$ and $5 and $10",
            "<https://example.org/$x$>",
            "<a title=\"$x$\">b</a>",
            "no sign at all",
        ] {
            assert_eq!(read(text, false), text);
            assert_eq!(read(text, true), text);
        }
        check(&[
            ("costs $5 for `a$b` and $x$", "costs \\$5 for `a$b` and ⟨x⟩"),
            ("`a` $x$ `$`", "`a` ⟨x⟩ `$`"),
            ("```\n$$ x\n```\n\n$x$", "```\n$$ x\n```\n\n⟨x⟩"),
            // A line without the marks of the list ends the table, and what follows is code.
            ("- a\n  |-|\nb\n    - $x$", "- a\n  |-|\nb\n    - $x$"),
            ("> a\n> |-|\n.`- a|b\n  -|-\n$x$`", "> a\n> |-|\n.`- a|b\n  -|-\n$x$`"),
        ]);
    }

    #[test]
    fn formulas_on_their_own() {
        check(&[
            ("$$x^2$$", "⟪x^2⟫"),
            ("so $$x^2$$ is", "so ⟪x^2⟫ is"),
            // The parser reads these itself.
            ("$$\nx\n$$", "$$\nx\n$$"),
            ("a\n$$\nx\n\n- y\n$$\nb $z$", "a\n$$\nx\n\n- y\n$$\nb ⟨z⟩"),
            ("> $$\n> x\n> $$", "> $$\n> x\n> $$"),
            // And these it would read up to the end of the answer.
            ("$$ x = 1\n+ 2 $$\n\n**b** $z$", "⟪ x = 1\n+ 2 ⟫\n\n**b** ⟨z⟩"),
            ("$$\nx = 1 $$\n\n**b**", "⟪\nx = 1 ⟫\n\n**b**"),
            ("- $$ x\n  + 2\n  $$\n- b", "- ⟪ x\n  + 2\n  ⟫\n- b"),
            ("> $$ x\n> + 2 $$\n\nb", "> ⟪ x\n + 2 ⟫\n\nb"),
            ("$$ 100 to spend\n\n**b**", "\\$\\$ 100 to spend\n\n**b**"),
            ("$$\nx\n\n**b**", "\\$\\$\nx\n\n**b**"),
        ]);
        // The end can still come.
        assert_eq!(read("$$\nx\n", true), "$$\nx\n");
        assert_eq!(read("a\n\n$$ x = 1\n", true), "a\n\n$$ x = 1\n");
    }

    #[test]
    fn the_last_sign_of_an_unfinished_answer_ends_nothing_yet() {
        for (text, now, done) in [
            ("$AAPL/$", "\\$AAPL/\\$", "⟨AAPL/⟩"),
            ("a $x$", "a \\$x\\$", "a ⟨x⟩"),
            ("a $x$ ", "a ⟨x⟩ ", "a ⟨x⟩ "),
            ("- $x$\n- b", "- ⟨x⟩\n- b", "- ⟨x⟩\n- b"),
            ("$$x$$", "⟪x⟫", "⟪x⟫"),
        ] {
            assert_eq!(read(text, true), now, "{text:?}");
            assert_eq!(read(text, false), done, "{text:?}");
        }
    }

    #[test]
    fn a_text_that_the_parser_cannot_read_stays_as_it_is() {
        for text in [
            "$$x$$\n=\n=\n$y$\n-",
            "--\n=\n=\n$$y$$\n=",
            "[a]:.\n-\n$x$\n-",
            "a\n===\n---\n$x$\n===",
            "$x$\n\n- a\n  |-|\n>   `",
            "$x$\n\n> a\n> |-|\n+ ><b title=",
        ] {
            assert_eq!(read(text, false), text);
        }
        check(&[("a\n===\n$x$\n---\n$y$", "a\n===\n⟨x⟩\n---\n⟨y⟩"), ("a\n---\n\n---\n\n$x$", "a\n---\n\n---\n\n⟨x⟩")]);
    }

    #[test]
    fn a_formula_that_cannot_be_drawn_stays_as_it_was_written() {
        check(&[
            ("a $\\bad{x_1}$ b $x$", "a \\$\\\\bad\\{x\\_1\\}\\$ b ⟨x⟩"),
            ("$$\\bad *x*$$", "\\$\\$\\\\bad \\*x\\*\\$\\$"),
        ]);
    }

    #[test]
    fn tables() {
        check(&[
            ("| a | b |\n|---|---|\n| $x_1$ | $\\|v\\|$ |", "| a | b |\n|---|---|\n| ⟨x_1⟩ | ⟨|v|⟩ |"),
            ("| $x$ | b |\n|---|---|\n| 1 | 2 |", "| ⟨x⟩ | b |\n|---|---|\n| 1 | 2 |"),
            // For the parser a row cannot begin with a dollar sign, but it can with an escaped one.
            ("a | b\n--|--\n$5 | $10", "a | b\n--|--\n\\$5 | \\$10"),
            ("a | b\n--|--\n$5 | $10\n    echo $HOME", "a | b\n--|--\n\\$5 | \\$10\n    echo $HOME"),
            ("a|b\n-|-\n$\n1.     $$x\n$$", "a|b\n-|-\n$\n1.     ⟪x\n⟫"),
            ("a|b\n-|-\n$\n1. <", "a|b\n-|-\n$\n1. <"),
            ("- |\n\n$\n1.     $\n$x$", "- |\n\n$\n1.     $\n$x$"),
        ]);
        let text = with_math("| a |\n|---|\n| $\\|v\\|$ |", false, &mut |_, _| true);
        assert_eq!(text.lines().last().unwrap().matches('|').count(), 2, "a formula must not split its cell: {text}");
    }
}
