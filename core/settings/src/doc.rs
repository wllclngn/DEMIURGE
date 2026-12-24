// A change made to a file's text. Everything but what the change is of stays
// as it was written, to the byte: Comments, order, spacing, and a list on
// one line or on many. toml_edit says where each table, key and value lies
// in the text, and the change is made there.
//
// What is written is then read again and held to what was asked: Where the
// file would say anything else, laid out in a way none of this foresaw, the
// change is refused and the text left alone.

use std::ops::Range;

use toml::Value;
use toml_edit::{Array, ArrayOfTables, ImDocument, Item, Table};

/// A step into a file: To a key of a table, or to an item of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Key(&'static str),
    At(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The key or the item there given a value, its table made where the
    /// file has none.
    Set(Vec<Step>, Value),
    /// An item put into the list there, at this place of it.
    Insert(Vec<Step>, usize, Value),
    /// The key there unset, or the item taken out of its list.
    Remove(Vec<Step>),
    /// The item there moved to another place of its list.
    Move(Vec<Step>, usize),
}

impl Change {
    pub fn path(&self) -> &[Step] {
        match self {
            Change::Set(path, _) | Change::Insert(path, ..) | Change::Remove(path) | Change::Move(path, _) => path,
        }
    }
}

/// The value a path leads to.
pub fn reach<'a>(from: &'a toml::Table, path: &[Step]) -> Option<&'a Value> {
    let (Step::Key(first), rest) = path.split_first()? else {
        return None;
    };
    rest.iter().try_fold(from.get(*first)?, |value, step| match step {
        Step::Key(key) => value.get(*key),
        Step::At(at) => value.get(*at),
    })
}

/// The text with the change made; or why it cannot be.
pub fn apply(text: &str, change: &Change) -> Result<String, String> {
    const LAID_OUT: &str = "the file is laid out in a way this window cannot change here";
    let doc = ImDocument::parse(text).map_err(|e| e.to_string())?;
    let mut asked = text.parse::<Value>().map_err(|e| e.to_string())?;
    alter(&mut asked, change.path(), change).ok_or("what this would change is not in the file")?;
    let made = altered(text, &doc, change).ok_or(LAID_OUT)?;
    if made.parse::<Value>().is_ok_and(|made| made == asked) { Ok(made) } else { Err(LAID_OUT.into()) }
}

// The change made to what a file says, whatever its text, at what is left of
// the path to it.
fn alter(within: &mut Value, path: &[Step], change: &Change) -> Option<()> {
    match path.split_first()? {
        (Step::Key(key), rest @ [_, ..]) => {
            let table = within.as_table_mut()?;
            let next = table.entry(*key).or_insert_with(|| Value::Table(toml::Table::new()));
            // The last of a list of tables goes with the list.
            if let (Change::Remove(_), [Step::At(0)], Some([Value::Table(_)])) = (change, rest, next.as_array().map(Vec::as_slice)) {
                table.remove(*key);
                return Some(());
            }
            alter(next, rest, change)
        }
        (Step::Key(key), []) => {
            let table = within.as_table_mut()?;
            match change {
                Change::Set(_, value) => drop(table.insert((*key).into(), value.clone())),
                Change::Remove(_) => drop(table.remove(*key)?),
                Change::Insert(_, at, value) => {
                    let items = table.entry(*key).or_insert_with(|| Value::Array(Vec::new())).as_array_mut()?;
                    if *at > items.len() {
                        return None;
                    }
                    items.insert(*at, value.clone());
                }
                Change::Move(..) => return None,
            }
            Some(())
        }
        (&Step::At(at), rest) => {
            let items = within.as_array_mut()?;
            let item = items.get_mut(at)?;
            match change {
                _ if !rest.is_empty() => return alter(item, rest, change),
                Change::Set(_, value) => *item = value.clone(),
                Change::Remove(_) => drop(items.remove(at)),
                Change::Move(_, to) if *to < items.len() => {
                    let item = items.remove(at);
                    items.insert(*to, item);
                }
                _ => return None,
            }
            Some(())
        }
    }
}

// What a path leads to in the text: A table under a header or of dotted
// keys, the entries of a list of tables under theirs, or a value.
#[derive(Clone, Copy)]
enum Node<'a> {
    Table(&'a Table),
    Entries(&'a ArrayOfTables),
    Value(&'a toml_edit::Value),
}

impl<'a> Node<'a> {
    fn of(item: &'a Item) -> Option<Self> {
        match item {
            Item::Table(table) => Some(Node::Table(table)),
            Item::ArrayOfTables(entries) => Some(Node::Entries(entries)),
            Item::Value(value) => Some(Node::Value(value)),
            Item::None => None,
        }
    }

    fn step(self, step: &Step) -> Option<Self> {
        match (self, step) {
            (Node::Table(table), Step::Key(key)) => table.get(key).and_then(Node::of),
            (Node::Entries(entries), Step::At(at)) => entries.get(*at).map(Node::Table),
            (Node::Value(value), Step::Key(key)) => value.as_inline_table()?.get(key).map(Node::Value),
            (Node::Value(value), Step::At(at)) => value.as_array()?.get(*at).map(Node::Value),
            _ => None,
        }
    }
}

fn find<'a>(doc: &'a ImDocument<&str>, path: &[Step]) -> Option<Node<'a>> {
    path.iter().try_fold(Node::Table(doc.as_table()), |node, step| node.step(step))
}

fn altered(text: &str, doc: &ImDocument<&str>, change: &Change) -> Option<String> {
    let (last, to) = change.path().split_last()?;
    let there = find(doc, change.path());
    match (change, last, there) {
        (Change::Set(_, value), _, Some(Node::Value(old))) => Some(with(text, old.span()?, &value.to_string())),
        (Change::Set(_, value), Step::Key(key), None) => set(text, doc, to, key, value),
        (Change::Insert(path, _, value), _, None) if value.is_table() => {
            Some(put(text, family(text, doc, path), &entry(path, value.as_table()?)))
        }
        (Change::Insert(path, _, value), Step::Key(key), None) => set(text, doc, &path[..path.len() - 1], key, &Value::Array(vec![value.clone()])),
        (Change::Insert(path, at, value), _, Some(Node::Entries(entries))) => {
            let entry = entry(path, value.as_table()?);
            Some(match entries.get(*at) {
                Some(next) => with(text, at_once(block(text, next)?.start), &format!("{entry}\n")),
                None => put(text, block(text, entries.get(at.checked_sub(1)?)?)?.end, &entry),
            })
        }
        (Change::Insert(_, at, value), _, Some(Node::Value(list))) => relisted(text, list.as_array()?, |items| {
            items.insert(*at, Listed { lead: None, value: value.to_string(), tail: String::new() });
        }),
        (Change::Remove(_), Step::Key(key), Some(Node::Value(value))) => unset(text, find(doc, to)?, key, value),
        (Change::Remove(_), Step::At(_), Some(Node::Table(gone))) => Some(cut(text, block(text, gone)?).0),
        (Change::Remove(_), Step::At(at), Some(Node::Value(gone))) => {
            let list = find(doc, to)?;
            let Node::Value(value) = list else { return None };
            let items = value.as_array()?;
            // The last of a list of tables goes with the list.
            match to.split_last()? {
                (Step::Key(key), over) if gone.is_inline_table() && items.len() == 1 => unset(text, find(doc, over)?, key, value),
                _ => relisted(text, items, |items| drop(items.remove(*at))),
            }
        }
        (Change::Move(_, place), Step::At(_), Some(Node::Table(moved))) => {
            let (text, moved) = cut(text, block(text, moved)?);
            let doc = ImDocument::parse(text.as_str()).ok()?;
            let Node::Entries(entries) = find(&doc, to)? else { return None };
            Some(match entries.get(*place) {
                Some(next) => with(&text, at_once(block(&text, next)?.start), &format!("{moved}\n")),
                None => put(&text, block(&text, entries.get(entries.len().checked_sub(1)?)?)?.end, &moved),
            })
        }
        (Change::Move(_, place), Step::At(at), Some(Node::Value(_))) => {
            let Node::Value(list) = find(doc, to)? else { return None };
            relisted(text, list.as_array()?, |items| {
                let item = items.remove(*at);
                items.insert(*place, item);
            })
        }
        _ => None,
    }
}

fn at_once(at: usize) -> Range<usize> {
    at..at
}

fn with(text: &str, range: Range<usize>, new: &str) -> String {
    format!("{}{new}{}", &text[..range.start], &text[range.end..])
}

// Where the line a point is on begins, and where the next one does.
fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

fn next_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |newline| at + newline + 1)
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

// The lines of a table under a header: From the comment right above the
// header to its last value's, and a comment right under that, where that one
// does not stand right above the next header.
fn block(text: &str, table: &Table) -> Option<Range<usize>> {
    let span = table.span()?;
    let mut start = line_start(text, span.start);
    while start > 0 && comment(&text[line_start(text, start - 1)..start]) {
        start = line_start(text, start - 1);
    }
    let end = next_line(text, span.end);
    let mut under = end;
    while comment(&text[under..next_line(text, under)]) {
        under = next_line(text, under);
    }
    Some(start..if blank(&text[under..next_line(text, under)]) { under } else { end })
}

// Lines put into the text where a table ends, a blank line before them where
// there is none; at the end of a text that lacks its last newline, that too.
fn put(text: &str, at: usize, lines: &str) -> String {
    let before = &text[..at];
    let gap = if before.lines().next_back().is_none_or(blank) { "" } else if before.ends_with('\n') { "\n" } else { "\n\n" };
    with(text, at_once(at), &format!("{gap}{lines}"))
}

// A table's lines taken out, with the blank line after them, or the one
// before where they were the last: The text without them, and they.
fn cut(text: &str, mut lines: Range<usize>) -> (String, String) {
    let mut taken = text[lines.clone()].to_string();
    if !taken.ends_with('\n') {
        taken.push('\n');
    }
    if lines.end < text.len() {
        let after = next_line(text, lines.end);
        if blank(&text[lines.end..after]) {
            lines.end = after;
        }
    } else if lines.start > 0 {
        let before = line_start(text, lines.start - 1);
        if blank(&text[before..lines.start]) {
            lines.start = before;
        }
    }
    (with(text, lines, ""), taken)
}

fn named(path: &[Step]) -> String {
    let keys = path.iter().map(|step| if let Step::Key(key) = step { key } else { "" });
    keys.collect::<Vec<_>>().join(".")
}

// An entry of a list of tables as it is written: Its header and its keys, in
// the order the window shows them.
fn entry(path: &[Step], values: &toml::Table) -> String {
    let order = crate::schema::entry(path).map(|entry| entry.keys).unwrap_or_default();
    let place = |key: &str| order.iter().position(|known| known.name == key).unwrap_or(order.len());
    let mut keys: Vec<(&String, &Value)> = values.iter().collect();
    keys.sort_by_key(|(key, _)| place(key));
    let lines: String = keys.iter().map(|(key, value)| format!("{key} = {value}\n")).collect();
    format!("[[{}]]\n{lines}", named(path))
}

// Where a table the file does not have yet is put: After the last of those
// that share its first name, or at the text's end.
fn family(text: &str, doc: &ImDocument<&str>, path: &[Step]) -> usize {
    fn last(text: &str, item: &Item) -> Option<usize> {
        match item {
            Item::Table(table) => {
                let own = block(text, table).map(|lines| lines.end);
                table.iter().filter_map(|(_, item)| last(text, item)).chain(own).max()
            }
            Item::ArrayOfTables(entries) => entries.iter().filter_map(|table| block(text, table)).map(|lines| lines.end).max(),
            _ => None,
        }
    }
    let first = path.first().and_then(|step| if let Step::Key(key) = step { doc.get(key) } else { None });
    first.and_then(|item| last(text, item)).unwrap_or(text.len())
}

// A key the file does not have given a value, in the table `to` leads to:
// After the last key that table has, written as that one is; between the
// braces of one written so; or under a header of its own.
fn set(text: &str, doc: &ImDocument<&str>, to: &[Step], key: &'static str, value: &Value) -> Option<String> {
    match find(doc, to) {
        Some(Node::Table(table)) => {
            let ends = |(name, item): (&str, &Item)| Some((item.as_value()?.span()?.end, table.key(name)?.span()?.start));
            if let Some((end, start)) = table.iter().filter_map(ends).max() {
                let line = format!("{}{key} = {value}\n", &text[line_start(text, start)..start]);
                return Some(under(text, end, &line));
            }
            if let Some(span) = table.span().filter(|span| !span.is_empty()) {
                return Some(under(text, span.end, &format!("{key} = {value}\n")));
            }
        }
        Some(Node::Value(braces)) => {
            let table = braces.as_inline_table()?;
            let last = table.iter().filter_map(|(_, value)| value.span()).map(|span| span.end).max();
            return Some(match last {
                Some(end) => with(text, at_once(end), &format!(", {key} = {value}")),
                None => with(text, braces.span()?, &format!("{{ {key} = {value} }}")),
            });
        }
        Some(Node::Entries(_)) => return None,
        None => {
            // Within braces a table that is missing is written there too.
            let (last, over) = to.split_last()?;
            if let (Step::Key(name), Some(Node::Value(_))) = (last, find(doc, over)) {
                let made = Value::Table([(key.to_string(), value.clone())].into_iter().collect());
                return set(text, doc, over, name, &made);
            }
        }
    }
    Some(put(text, family(text, doc, to), &format!("[{}]\n{key} = {value}\n", named(to))))
}

// A line put under the one a point is on.
fn under(text: &str, at: usize, line: &str) -> String {
    let next = next_line(text, at);
    let newline = if text[..next].ends_with('\n') { "" } else { "\n" };
    with(text, at_once(next), &format!("{newline}{line}"))
}

// A key taken out of its table: Its lines, a comment above them left where
// it is, or its part between the braces of a table written so.
fn unset(text: &str, table: Node, key: &str, value: &toml_edit::Value) -> Option<String> {
    let end = value.span()?.end;
    match table {
        Node::Table(table) => {
            let start = table.key(key)?.span()?.start;
            Some(with(text, line_start(text, start)..next_line(text, end), ""))
        }
        Node::Value(braces) => {
            let table = braces.as_inline_table()?;
            let start = table.get_key_value(key)?.0.span()?.start;
            let others = || table.iter().filter(|(name, _)| *name != key).filter_map(|(name, value)| Some((table.get_key_value(name)?.0.span()?.start, value.span()?.end)));
            // With the comma before it, or after it where it is the first.
            let before = others().map(|(_, end)| end).filter(|&end| end < start).max();
            let after = others().map(|(start, _)| start).filter(|&start| start > end).min();
            Some(with(text, before.unwrap_or(start)..if before.is_some() { end } else { after.unwrap_or(end) }, ""))
        }
        Node::Entries(_) => None,
    }
}

// An item of a list in brackets as the file has it: What is before it, blank
// or a comment and its line, or none where its place says that; itself; and
// what is after it on its line, a comment most often.
struct Listed {
    lead: Option<String>,
    value: String,
    tail: String,
}

// A list in brackets written again with its items changed, each taking its
// own comments along: One on one line stays on one, and one with a line to
// each item has one for each.
fn relisted(text: &str, list: &Array, change: impl FnOnce(&mut Vec<Listed>)) -> Option<String> {
    // The last line of what leads to an item, its indent with it.
    let line = |lead: &str| lead[lead.rfind('\n').unwrap_or(0)..].to_string();
    let span = list.span()?;
    let spans: Vec<Range<usize>> = list.iter().map(|value| value.span()).collect::<Option<_>>()?;
    let mut items: Vec<Listed> = Vec::with_capacity(spans.len() + 1);
    let mut lead = text[span.start + 1..spans.first().map_or(span.end - 1, |first| first.start)].to_string();
    // What is before the first item, and before any other.
    let first = if blank(&lead) { lead.clone() } else { line(&lead) };
    let mut rest = if first.contains('\n') { line(&first) } else { " ".into() };
    let mut comma = false;
    for (nth, at) in spans.iter().enumerate() {
        // What is between this item and the next: Its comma, then the rest
        // of its line, which is its own, then what leads to the next.
        let between = &text[at.end..spans.get(nth + 1).map_or(span.end - 1, |next| next.start)];
        let own = comma_in(between);
        comma = own.is_some();
        let (before, after) = own.map_or(("", between), |comma| (&between[..comma], &between[comma + 1..]));
        let ends = after.find('\n').unwrap_or(0);
        let lead = std::mem::replace(&mut lead, after[ends..].to_string());
        if nth == 1 {
            rest = line(&lead);
        }
        let lead = (nth > 0 || !blank(&lead)).then_some(lead);
        items.push(Listed { lead, value: format!("{}{before}", &text[at.clone()]), tail: after[..ends].to_string() });
    }
    // The first item of a list on one line lies against both brackets.
    let (first, close) = if spans.is_empty() && blank(&lead) && !lead.contains('\n') { (String::new(), String::new()) } else { (first, lead) };

    change(&mut items);
    let count = items.len();
    let mut made = String::from("[");
    // Whatever follows a comment begins on the next line.
    let mut commented = false;
    let mut put = |made: &mut String, lead: &str, tail: &str| {
        if commented && !lead.starts_with('\n') {
            made.push('\n');
        }
        made.push_str(lead);
        commented = tail.contains('#');
    };
    for (nth, item) in items.into_iter().enumerate() {
        let lead = if nth == 0 { item.lead.filter(|lead| !blank(lead)).unwrap_or_else(|| first.clone()) } else { item.lead.unwrap_or_else(|| rest.clone()) };
        put(&mut made, &lead, &item.tail);
        made.push_str(&item.value);
        if nth + 1 < count || comma {
            made.push(',');
        }
        made.push_str(&item.tail);
    }
    put(&mut made, &close, "");
    made.push(']');
    Some(with(text, span, &made))
}

// The comma between two items of a list, past any comment before it.
fn comma_in(between: &str) -> Option<usize> {
    let mut comment = false;
    between.char_indices().find_map(|(at, c)| {
        comment = c == '#' || comment && c != '\n';
        (c == ',' && !comment).then_some(at)
    })
}
