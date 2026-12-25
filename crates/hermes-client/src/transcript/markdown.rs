//! Finds where markdown reads inline marks, and which parts of such a text it takes literally. Only as much as the
//! attachments and formulas of an answer need: the window parses the text itself. It follows the `markdown` crate, which the window
//! uses, also where that differs from CommonMark.

use std::ops::Range;

/// The text of one paragraph, heading or table cell: the part of each of its lines behind list marks and `>`.
pub(super) struct Inline {
    pub lines: Vec<Range<usize>>,
    pub cell: bool,
}

pub(super) fn inlines(text: &str) -> Vec<Inline> {
    let mut scan = Scan {
        text,
        containers: Vec::new(),
        leaf: Leaf::None,
        forgot: None,
        underlined: false,
        head: false,
        lost: false,
        out: Vec::new(),
    };
    let mut at = if text.starts_with('\u{feff}') { 3 } else { 0 };
    while at < text.len() && !scan.lost {
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        let line = at..end - usize::from(text[at..end].ends_with('\r'));
        scan.line(line);
        at = end + 1;
    }
    if !scan.lost {
        scan.close();
    }
    scan.out
}

enum Container {
    Quote,
    /// A list item or a footnote with the columns its lines are indented by. `empty`: nothing followed its mark yet.
    Item {
        indent: usize,
        empty: bool,
    },
}

enum Leaf {
    None,
    Paragraph(Vec<Range<usize>>),
    Table,
    /// Code or a formula, with the character and the length of its fence.
    Fence(u8, usize),
    /// HTML up to a line with this text, or up to an empty line.
    Html(Option<&'static str>),
}

/// A place in a line. A tab can belong to two containers, so columns are counted beside bytes.
#[derive(Clone)]
struct Cursor<'a> {
    text: &'a str,
    at: usize,
    end: usize,
    column: usize,
    /// Columns of a tab that is used up in part: those that were taken and those that are left.
    taken: usize,
    left: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..self.end]
    }

    fn blank(&self) -> bool {
        self.rest().bytes().all(|b| matches!(b, b' ' | b'\t'))
    }

    /// Takes white space of up to `most` columns and tells how many there were.
    fn indent(&mut self, most: usize) -> usize {
        let mut count = 0;
        while count < most {
            if self.left == 0 {
                self.left = match self.rest().bytes().next() {
                    Some(b' ') => 1,
                    Some(b'\t') => 4 - self.column % 4,
                    _ => break,
                };
                self.taken = 0;
                self.at += 1;
            }
            self.left -= 1;
            self.taken += 1;
            self.column += 1;
            count += 1;
        }
        count
    }

    /// The way from `start` as the parser counts it for a list item: a tab is one column when it is used up.
    fn since(&self, start: &Cursor) -> usize {
        self.at - start.at + start.left + if self.left > 0 { self.taken - 1 } else { 0 }
    }

    fn skip(&mut self, bytes: usize) {
        self.at += bytes;
        self.column += bytes;
    }
}

struct Scan<'a> {
    text: &'a str,
    containers: Vec<Container>,
    leaf: Leaf,
    /// The last line began a paragraph and ended a list or a quote. The parser forgets then that a paragraph is open, and
    /// the next line can start what does not interrupt one: a container, or, with `Some(true)`, any block.
    forgot: Option<bool>,
    /// The last line made a heading of a paragraph. Another such line belongs to it.
    underlined: bool,
    /// The last line can be the head of a table.
    head: bool,
    /// The rest is read in a way that is not worth following.
    lost: bool,
    out: Vec<Inline>,
}

/// The parser does not look for a table in a line that begins with one of these.
const NO_TABLE: [char; 9] = ['#', '$', '`', '~', '*', '_', '{', 'e', 'i'];

impl Scan<'_> {
    fn line(&mut self, line: Range<usize>) {
        let mut cursor = Cursor { text: self.text, at: line.start, end: line.end, column: 0, taken: 0, left: 0 };
        let mut open = 0;
        for container in &mut self.containers {
            let mut next = cursor.clone();
            let goes_on = match container {
                Container::Quote => next.indent(4) < 4 && quote(&mut next),
                Container::Item { empty, .. } if next.blank() => !*empty,
                Container::Item { indent, empty } => {
                    *empty = false;
                    next.indent(*indent) == *indent
                }
            };
            if !goes_on {
                break;
            }
            cursor = next;
            open += 1;
        }
        let inside = open == self.containers.len();
        if inside {
            match self.leaf {
                Leaf::Fence(mark, length) => {
                    if closes(cursor, mark, length) {
                        self.leaf = Leaf::None;
                    }
                    return;
                }
                Leaf::Html(end) => {
                    if end.map_or(cursor.blank(), |end| ends_html(cursor.rest(), end)) {
                        self.leaf = Leaf::None;
                    }
                    return;
                }
                _ => {}
            }
        }
        let forgot = self.forgot.take();
        let paragraph = inside && matches!(self.leaf, Leaf::Paragraph(_));
        let pipe = match &self.leaf {
            Leaf::Paragraph(lines) => {
                lines.last().is_some_and(|line| self.text[line.clone()].trim_end().ends_with('|'))
            }
            _ => false,
        };
        let table = matches!(self.leaf, Leaf::Table);
        let mut fresh = false;
        loop {
            let mut next = cursor.clone();
            if next.indent(4) == 4 {
                break;
            }
            let container = if quote(&mut next) {
                Container::Quote
            } else if let Some(indent) = item(&cursor, &mut next, paragraph && forgot.is_none()) {
                Container::Item { indent, empty: next.blank() }
            } else if let Some(length) = footnote(next.rest()) {
                next.skip(length);
                next.indent(usize::MAX);
                Container::Item { indent: 4, empty: false }
            } else {
                break;
            };
            if !fresh {
                // With some texts the parser gives up, and the window shows the whole answer letter by letter. One is code
                // in a list item that the next list cuts off.
                if matches!(self.leaf, Leaf::Fence(..) | Leaf::Html(_)) && matches!(container, Container::Item { .. }) {
                    self.out.clear();
                    self.lost = true;
                    return;
                }
                self.leave(inside, open);
                fresh = true;
            }
            self.containers.push(container);
            cursor = next;
        }
        // Another is a list or a quote with HTML or an indented mark right behind a table.
        let inner = cursor.rest().trim_start();
        let mark = inner.len() < cursor.rest().len() && inner.starts_with(['`', '~', '$', '*', '_', '{', '#']);
        if fresh && table && (mark || inner.starts_with('<')) {
            self.out.clear();
            self.lost = true;
            return;
        }
        let interrupts = paragraph && forgot != Some(true);
        if paragraph
            && !interrupts
            && (cursor.clone().indent(4) == 4 || opens_html(cursor.rest().trim_start(), false) == Some(None))
        {
            self.close();
        }
        // The parser takes such lines for something else than they are: one without the marks of its list or quote that
        // goes on with a paragraph or even a heading, and HTML after a line that could be the head of a table.
        let tag = cursor.rest().trim_start().starts_with('<');
        let open_paragraph = matches!(self.leaf, Leaf::Paragraph(_));
        let strange = open_paragraph && (forgot == Some(true) || tag) || self.underlined;
        if fresh && pipe && tag || !inside && !fresh && !cursor.blank() && strange {
            self.lost = true;
            // See above.
            let marks = |c: char| c.is_ascii_digit() || " \t>-*+.)".contains(c);
            let cut = |line: &str| {
                let inner = line.trim_start_matches(marks);
                inner.len() < line.len() && (fence(inner).is_some() || inner.starts_with('<'))
            };
            if self.text[line.start..].lines().any(cut) {
                self.out.clear();
            }
            return;
        }
        self.leaf(cursor, inside || fresh, open, interrupts);
    }

    /// `inside`: the line belongs to all open containers. `interrupts`: a paragraph was open there before the line.
    fn leaf(&mut self, cursor: Cursor, inside: bool, open: usize, interrupts: bool) {
        let mut next = cursor.clone();
        let indented = next.indent(4) == 4;
        let rest = next.rest();
        let paragraph = matches!(self.leaf, Leaf::Paragraph(_));
        let underlined = std::mem::take(&mut self.underlined);
        // With a second such line behind a heading, or one behind the address of a reference, the parser can give up.
        let addresses = matches!(&self.leaf, Leaf::Paragraph(lines) if self.is_address(lines));
        if (underlined || addresses) && inside && !indented && !cursor.blank() && is_underline(rest) {
            self.out.clear();
            self.lost = true;
            return;
        }
        if cursor.blank() {
            self.leave(inside, open);
            return;
        }
        if indented && !paragraph && !interrupts {
            // Code.
            self.leave(inside, open);
            return;
        }
        if !indented {
            let leaf = if let Some((mark, length)) = fence(rest) {
                Some(Leaf::Fence(mark, length))
            } else if let Some(end) = opens_html(rest, interrupts) {
                Some(if end.is_some_and(|end| ends_html(rest, end)) { Leaf::None } else { Leaf::Html(end) })
            } else if paragraph && inside && is_underline(rest) {
                self.underlined = true;
                Some(Leaf::None)
            } else if is_rule(rest) {
                Some(Leaf::None)
            } else {
                None
            };
            if let Some(leaf) = leaf {
                self.leave(inside, open);
                self.leaf = leaf;
                return;
            }
            if is_heading(rest) {
                self.leave(inside, open);
                let line = next.at..next.end;
                self.out.push(Inline { lines: vec![line], cell: false });
                return;
            }
        }
        next.indent(usize::MAX);
        let line = next.at..next.end;
        let was_head = std::mem::replace(&mut self.head, !indented && !cursor.rest().starts_with(NO_TABLE));
        if inside && self.head && matches!(self.leaf, Leaf::Table) {
            return self.row(line);
        }
        if let Leaf::Paragraph(lines) = &mut self.leaf {
            // Without the marks of its containers a line still goes on with their paragraph.
            let head = lines.last().cloned().unwrap_or_default();
            if inside && was_head && !indented && is_table(&self.text[head.clone()], rest) {
                lines.pop();
                self.close();
                self.row(head);
                self.leaf = Leaf::Table;
            } else {
                lines.push(line);
            }
            return;
        }
        let after_table = matches!(self.leaf, Leaf::Table);
        self.leave(inside, open);
        self.leaf = Leaf::Paragraph(vec![line]);
        self.forgot = (!inside).then(|| after_table || !self.head || rest.trim_end() == "|");
        self.head &= inside || !after_table;
    }

    /// Whether these lines can begin with `[name]: address`.
    fn is_address(&self, lines: &[Range<usize>]) -> bool {
        let mut lines = lines.iter().map(|line| &self.text[line.clone()]).peekable();
        lines.peek().is_some_and(|line| line.starts_with('[')) && lines.any(|line| line.contains("]:"))
    }

    fn row(&mut self, line: Range<usize>) {
        for cell in cells(&self.text[line.clone()]) {
            let cell = line.start + cell.start..line.start + cell.end;
            self.out.push(Inline { lines: vec![cell], cell: true });
        }
    }

    /// Ends the open block and the containers that the line does not belong to.
    fn leave(&mut self, inside: bool, open: usize) {
        self.close();
        if !inside {
            self.containers.truncate(open);
        }
    }

    fn close(&mut self) {
        if let Leaf::Paragraph(lines) = std::mem::replace(&mut self.leaf, Leaf::None)
            && !lines.is_empty()
        {
            self.out.push(Inline { lines, cell: false });
        }
    }
}

fn quote(cursor: &mut Cursor) -> bool {
    let quote = cursor.rest().starts_with('>');
    if quote {
        cursor.skip(1);
        cursor.indent(1);
    }
    quote
}

/// Moves behind the mark of a list item. The result is the indent of the lines that belong to it, counted from `start`.
fn item(start: &Cursor, cursor: &mut Cursor, interrupts: bool) -> Option<usize> {
    let rest = cursor.rest();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let mark = match rest.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' if digits == 0 && !is_rule(rest) => 1,
        b'.' | b')' if (1..10).contains(&digits) && !(interrupts && &rest[..digits] != "1") => digits + 1,
        _ => return None,
    };
    let mut next = cursor.clone();
    next.skip(mark);
    if next.blank() {
        if interrupts {
            return None;
        }
        *cursor = next;
        // Of a line end with two characters the parser counts the first one.
        let end = usize::from(cursor.text[cursor.at..].starts_with('\r'));
        return Some(cursor.since(start) + 1 + end);
    }
    let mut wide = next.clone();
    match wide.indent(5) {
        0 => return None,
        5 => drop(next.indent(1)),
        _ => next = wide,
    }
    *cursor = next;
    Some(cursor.since(start))
}

/// The length of `[^name]:` at the start.
fn footnote(rest: &str) -> Option<usize> {
    let name = rest.strip_prefix("[^")?;
    let mut escaped = false;
    for (at, c) in name.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            ']' => return (at > 0 && name[at..].starts_with("]:")).then_some(at + 4),
            '[' | ' ' | '\t' => return None,
            _ => {}
        }
    }
    None
}

fn fence(rest: &str) -> Option<(u8, usize)> {
    let mark = *rest.as_bytes().first()?;
    let least = match mark {
        b'`' | b'~' => 3,
        b'$' => 2,
        _ => return None,
    };
    let length = run(rest, mark);
    (length >= least && (mark == b'~' || !rest[length..].contains(char::from(mark)))).then_some((mark, length))
}

fn closes(mut cursor: Cursor, mark: u8, length: usize) -> bool {
    if cursor.indent(4) == 4 {
        return false;
    }
    let count = run(cursor.rest(), mark);
    cursor.skip(count);
    count >= length && cursor.blank()
}

fn run(text: &str, mark: u8) -> usize {
    text.bytes().take_while(|b| *b == mark).count()
}

fn is_heading(rest: &str) -> bool {
    let level = run(rest, b'#');
    (1..=6).contains(&level) && matches!(rest.as_bytes().get(level), None | Some(b' ' | b'\t'))
}

fn is_rule(rest: &str) -> bool {
    let mut marks = rest.bytes().filter(|b| !matches!(b, b' ' | b'\t'));
    let Some(mark @ (b'-' | b'*' | b'_')) = marks.next() else { return false };
    let mut count = 1;
    marks.all(|b| {
        count += 1;
        b == mark
    }) && count >= 3
}

/// The line that makes a heading of the paragraph above it.
fn is_underline(rest: &str) -> bool {
    let line = rest.trim_end_matches([' ', '\t']);
    line.bytes().all(|b| b == b'=') || line.bytes().all(|b| b == b'-')
}

/// `head` and the line `rest` below it start a table.
fn is_table(head: &str, rest: &str) -> bool {
    let rest = rest.trim_end_matches([' ', '\t']);
    let marks = rest.contains(['|', ':']) && rest.bytes().all(|b| matches!(b, b'|' | b':' | b'-' | b' ' | b'\t'));
    let is_mark = |cell: Range<usize>| {
        let cell = &rest[cell];
        let dashes = cell.strip_prefix(':').unwrap_or(cell);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        !dashes.is_empty() && dashes.bytes().all(|b| b == b'-')
    };
    let columns = cells(rest);
    marks && columns.len() == cells(head).len() && columns.into_iter().all(is_mark)
}

/// The cells of a row without the white space around them.
fn cells(row: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let bytes = row.as_bytes();
    let (mut start, mut at) = (0, 0);
    let mut cell = |start: usize, end: usize, edge: bool| {
        let text = row[start..end].trim_matches([' ', '\t']);
        if !(edge && text.is_empty()) {
            let start = end - row[start..end].trim_start_matches([' ', '\t']).len();
            found.push(start..start + text.len());
        }
    };
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if matches!(bytes.get(at + 1), Some(b'\\' | b'|')) => at += 1,
            b'|' => {
                cell(start, at, start == 0);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    cell(start, bytes.len(), true);
    found
}

/// HTML that ends only with a certain text.
const RAW: [(&str, &str); 4] =
    [("script", "</script>"), ("pre", "</pre>"), ("style", "</style>"), ("textarea", "</textarea>")];

/// Tags that start a block of HTML wherever they begin a line.
const BLOCKS: &str = " address article aside base basefont blockquote body caption center col colgroup dd details \
    dialog dir div dl dt fieldset figcaption figure footer form frame frameset h1 h2 h3 h4 h5 h6 head header hr html \
    iframe legend li link main menu menuitem nav noframes ol optgroup option p param search section summary table \
    tbody td tfoot th thead title tr track ul ";

/// The text that ends the block of HTML which starts with this line, if one does.
fn opens_html(rest: &str, interrupts: bool) -> Option<Option<&'static str>> {
    let tag = rest.strip_prefix('<')?;
    if tag.starts_with("!--") {
        return Some(Some("-->"));
    } else if tag.starts_with('?') {
        return Some(Some("?>"));
    } else if tag.starts_with("![CDATA[") {
        return Some(Some("]]>"));
    } else if tag.strip_prefix('!').is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic())) {
        return Some(Some(">"));
    }
    let name = tag.strip_prefix('/').unwrap_or(tag);
    let length = name.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'-').count();
    let (name, after) = name.split_at(length);
    let name = name.to_ascii_lowercase();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let ends = matches!(after.as_bytes().first(), None | Some(b' ' | b'\t' | b'>'));
    if ends
        && !tag.starts_with('/')
        && let Some((_, end)) = RAW.iter().find(|(raw, _)| *raw == name)
    {
        return Some(Some(end));
    }
    if (ends || after.starts_with("/>")) && BLOCKS.contains(&format!(" {name} ")) {
        return Some(None);
    }
    let whole = html(rest, true).is_some_and(|end| rest[end..].bytes().all(|b| matches!(b, b' ' | b'\t')));
    (whole && !interrupts).then_some(None)
}

fn ends_html(line: &str, end: &str) -> bool {
    if end.starts_with("</") {
        return RAW.iter().any(|(_, end)| line.to_ascii_lowercase().contains(end));
    }
    // The parser takes brackets in pairs, so "]]]>" is no end.
    let brackets = |at: usize| line[..at].len() - line[..at].trim_end_matches(']').len();
    line.match_indices(end).any(|(at, _)| end != "]]>" || brackets(at) % 2 == 0)
}

/// The parts of a text that show no picture in their middle: code, formulas, HTML, addresses, and the words of a link.
pub(super) fn literals(text: &str) -> Vec<Range<usize>> {
    struct Bracket {
        at: usize,
        image: bool,
        /// A link holds no other link.
        dead: bool,
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut brackets: Vec<Bracket> = Vec::new();
    // Marks without a partner. The next one of that length has none either.
    let mut alone = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        // Inside of a character nothing begins.
        let rest = text.get(at..).unwrap_or_default();
        match bytes[at] {
            b'\\' => at += 1 + usize::from(bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation)),
            mark @ (b'`' | b'$') => {
                let length = run(rest, mark);
                let close = if alone.contains(&(mark, length)) { None } else { partner(rest, mark, length) };
                match close {
                    Some(end) => {
                        out.push(at..at + end);
                        at += end;
                    }
                    None => {
                        alone.push((mark, length));
                        at += length;
                    }
                }
            }
            b'<' => match autolink(rest).or_else(|| html(rest, false)) {
                Some(end) => {
                    out.push(at..at + end);
                    at += end;
                }
                None => at += 1,
            },
            b'!' if rest.starts_with("![") => {
                brackets.push(Bracket { at, image: true, dead: false });
                at += 2;
            }
            b'[' => {
                brackets.push(Bracket { at, image: false, dead: false });
                at += 1;
            }
            b']' => {
                at += 1;
                let Some(open) = brackets.pop().filter(|open| !open.dead) else { continue };
                if let Some(end) = target(&text[at..]) {
                    at += end;
                    out.push(open.at..at);
                    if !open.image {
                        brackets.iter_mut().filter(|other| !other.image).for_each(|other| other.dead = true);
                    }
                } else if text[at..].starts_with('[') || open.image {
                    // Whether it names an address is not known here.
                    out.push(open.at..at);
                }
            }
            b'h' | b'H' | b'w' | b'W' if let Some(end) = web_address(rest) => {
                out.push(at..at + end);
                // Up to where such an address goes is hard to tell when it holds other marks.
                let mark = rest[..end].find(['`', '$', '\\', '[', ']']).unwrap_or(end);
                at += mark;
                let after = text[at..].strip_prefix(']').map(|after| after.starts_with(['(', '[', ' ', '\t', '\n']));
                if mark < end && after != Some(true) {
                    out.push(brackets.first().map_or(at, |open| open.at).min(at - mark)..text.len());
                    return out;
                }
            }
            _ => at += 1,
        }
    }
    out
}

/// The end of the address of a web page that is written without any marks.
fn web_address(text: &str) -> Option<usize> {
    let starts = |start: &str| text.get(..start.len()).is_some_and(|text| text.eq_ignore_ascii_case(start));
    let web = ["http://", "https://", "www."].into_iter().any(starts);
    web.then(|| text.find(|c: char| c.is_ascii_whitespace() || c == '<').unwrap_or(text.len()))
}

/// Lines of a paragraph that start code, a formula or a table after something was taken out of them.
pub(super) fn new_blocks(paragraph: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut lines = paragraph.split('\n').peekable();
    while let Some(line) = lines.next() {
        if fence(line).is_some()
            || opens_html(line, false).is_some()
            || lines.peek().is_some_and(|next| is_table(line, next))
        {
            out.push(at..at + line.len());
        }
        at += line.len() + 1;
    }
    out
}

/// The end of the code or formula that starts with `length` marks.
fn partner(text: &str, mark: u8, length: usize) -> Option<usize> {
    let mut at = length;
    loop {
        at += text[at..].find(char::from(mark))?;
        let found = run(&text[at..], mark);
        at += found;
        if found == length {
            return Some(at);
        }
    }
}

fn autolink(text: &str) -> Option<usize> {
    let inner = text[1..].split_once('>')?.0;
    let scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let link = inner.split_once(':').is_some_and(|(name, rest)| {
        (2..=32).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.chars().all(scheme)
            && !rest.contains(|c: char| c.is_ascii_control() || matches!(c, ' ' | '<'))
    });
    let label = |label: &str| {
        !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !label.ends_with('-')
    };
    let sign = |b: u8| b.is_ascii_alphanumeric() || b"#$%&'*+-./=?^_`{|}~".contains(&b);
    let mail = inner
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && name.bytes().all(sign) && host.split('.').all(label));
    (link || mail).then_some(inner.len() + 2)
}

/// The end of the tag, comment or the like at the start. A tag that is a `block` of its own follows other rules.
fn html(text: &str, block: bool) -> Option<usize> {
    let until = |start: usize, end: &str| Some(start + text.get(start..)?.find(end)? + end.len());
    if text.starts_with("<!-->") {
        return Some(5);
    } else if text.starts_with("<!--->") {
        return Some(6);
    } else if text.starts_with("<!--") {
        return until(4, "-->");
    } else if text.starts_with("<?") {
        return until(2, "?>");
    } else if text.starts_with("<![CDATA[") {
        return until(9, "]]>");
    } else if let Some(name) = text.strip_prefix("<!") {
        return if name.starts_with(|c: char| c.is_ascii_alphabetic()) { until(2, ">") } else { None };
    }
    let bytes = text.as_bytes();
    let space = |at: usize| at + bytes[at..].iter().take_while(|b| b.is_ascii_whitespace()).count();
    let closing = text.starts_with("</");
    let mut at = 1 + usize::from(closing);
    if !bytes.get(at)?.is_ascii_alphabetic() {
        return None;
    }
    at += bytes[at..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'-').count();
    loop {
        let next = space(at);
        match bytes.get(next)? {
            b'>' => return Some(next + 1),
            b'/' if !closing && bytes.get(next + 1) == Some(&b'>') => return Some(next + 2),
            b'0'..=b'9' if !block => return None,
            b if !closing && next > at && (b.is_ascii_alphanumeric() || matches!(b, b'_' | b':')) => {}
            _ => return None,
        }
        let name = |b: &&u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-');
        at = next + bytes[next..].iter().take_while(name).count();
        while bytes.get(space(at)) == Some(&b'=') {
            let value = space(space(at) + 1);
            at = match bytes.get(value)? {
                quote @ (b'"' | b'\'') => value + 2 + text[value + 1..].find(char::from(*quote))?,
                b'<' | b'=' | b'>' | b'`' => return None,
                _ => {
                    let from = value + if block { 0 } else { text[value..].chars().next()?.len_utf8() };
                    from + text[from..].find(|c: char| c.is_ascii_whitespace() || "\"'<=>`/".contains(c))?
                }
            };
            if !block {
                if matches!(*bytes.get(at)?, b'"' | b'\'' | b'<' | b'=' | b'`') {
                    return None;
                }
                break;
            }
        }
    }
}

/// The end of `(address "title")` at the start.
fn target(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let space = |at: usize| at + bytes[at..].iter().take_while(|b| b.is_ascii_whitespace()).count();
    let escape = |at: usize| usize::from(bytes[at] == b'\\' && bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation));
    if !text.starts_with('(') {
        return None;
    }
    let mut at = space(1);
    if bytes.get(at) == Some(&b'<') {
        at += 1;
        while *bytes.get(at)? != b'>' {
            if matches!(bytes[at], b'<' | b'\n') {
                return None;
            }
            at += 1 + escape(at);
        }
        at += 1;
    } else {
        let mut depth = 0;
        loop {
            match *bytes.get(at)? {
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                b if b.is_ascii_whitespace() && depth == 0 => break,
                b if b.is_ascii_whitespace() || b.is_ascii_control() => return None,
                _ => {}
            }
            at += 1 + escape(at);
        }
    }
    let next = space(at);
    if *bytes.get(next)? == b')' {
        return Some(next + 1);
    }
    let close = match bytes[next] {
        b'(' => b')',
        quote @ (b'"' | b'\'') => quote,
        _ => return None,
    };
    if next == at {
        return None;
    }
    at = next + 1;
    while *bytes.get(at)? != close {
        at += 1 + escape(at);
    }
    at = space(at + 1);
    (*bytes.get(at)? == b')').then_some(at + 1)
}
