// SPDX-License-Identifier: MIT OR Apache-2.0

//! The NBT view of an item stack: its id, damage, count and tag as indented,
//! typed text (the Item Inspector mod, ADR-0114).
//!
//! The text is meant to be read, not parsed back: containers show how many
//! entries they hold, numbers have no type suffix and formatting codes stay
//! as they are. The tag comes from the server, so everything is bounded: long
//! strings, big containers and the view as a whole end with how much was left
//! out, and a tag that does not parse becomes an error line.

use umicraft_protocol::packets::play::ItemStack;

use crate::items;
use crate::nbt::Nbt;

/// Lines after which containers stop listing their entries.
const MAX_LINES: usize = 1000;
/// Entries shown of one list or compound.
const MAX_ENTRIES: usize = 256;
/// Numbers shown of one byte or int array, which stays on one line.
const MAX_ARRAY_VALUES: usize = 32;
/// Characters shown of one string.
const MAX_STRING_CHARS: usize = 512;

/// What a piece of an NBT line is; the caller gives each kind its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NbtToken {
    /// The name of an entry.
    Key,
    /// The content of a string, without its quotes.
    Text,
    /// A number.
    Number,
    /// Quotes, brackets, colons and commas.
    Punctuation,
    /// A remark that is not in the data: an entry count, the numeric id, how
    /// much was left out.
    Hint,
    /// Why the tag cannot be shown.
    Error,
}

/// One line of the view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NbtLine {
    /// The nesting level, `0` for the fields of the stack.
    pub indent: usize,
    /// The pieces of the line, drawn back to back.
    pub spans: Vec<(NbtToken, String)>,
}

impl NbtLine {
    fn new(indent: usize) -> Self {
        Self {
            indent,
            spans: Vec::new(),
        }
    }

    fn push(&mut self, token: NbtToken, text: impl Into<String>) {
        self.spans.push((token, text.into()));
    }

    fn key(&mut self, name: &str) {
        self.push(NbtToken::Key, bounded(name));
        self.push(NbtToken::Punctuation, ": ");
    }

    fn string(&mut self, text: &str) {
        self.push(NbtToken::Punctuation, "'");
        self.push(NbtToken::Text, bounded(text));
        self.push(NbtToken::Punctuation, "'");
    }
}

/// Lists the content of `stack`: `id`, `Damage`, `Count` and, when it has one,
/// its `tag`.
///
/// An item the registry does not know shows its numeric id only.
///
/// ```
/// use umicraft_game::inventory::tooltip::nbt_lines;
/// use umicraft_protocol::packets::play::ItemStack;
///
/// let stack = ItemStack { item_id: 377, stack_size: 1, damage: 0, nbt: None };
/// let first: String = nbt_lines(&stack)[0].spans.iter().map(|(_, s)| s.as_str()).collect();
/// assert_eq!(first, "id: 'minecraft:blaze_powder', #377");
/// ```
#[must_use]
pub fn nbt_lines(stack: &ItemStack) -> Vec<NbtLine> {
    let mut id = NbtLine::new(0);
    id.key("id");
    if let Some(def) = items::lookup(i32::from(stack.item_id)) {
        id.string(&format!("minecraft:{}", def.name));
        id.push(NbtToken::Punctuation, ", ");
        id.push(NbtToken::Hint, format!("#{}", stack.item_id));
    } else {
        id.push(NbtToken::Number, stack.item_id.to_string());
        id.push(NbtToken::Punctuation, ",");
    }

    let mut view = View { lines: vec![id] };
    let tagged = stack.nbt.is_some();
    view.entry(0, Some("Damage"), &Nbt::Short(stack.damage), true);
    view.entry(0, Some("Count"), &Nbt::Byte(stack.stack_size), tagged);
    match stack.nbt.as_deref().map(Nbt::parse) {
        Some(Ok(tag)) => view.entry(0, Some("tag"), &tag, false),
        Some(Err(error)) => {
            let mut line = NbtLine::new(0);
            line.key("tag");
            line.push(NbtToken::Error, error.to_string());
            view.lines.push(line);
        }
        None => {}
    }
    view.lines
}

/// The lines written so far.
struct View {
    lines: Vec<NbtLine>,
}

impl View {
    /// Writes one named or listed value, followed by a comma when `more`
    /// entries come after it.
    fn entry(&mut self, indent: usize, name: Option<&str>, value: &Nbt, more: bool) {
        let mut line = NbtLine::new(indent);
        if let Some(name) = name {
            line.key(name);
        }
        match value {
            Nbt::Byte(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::Short(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::Int(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::Long(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::Float(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::Double(v) => line.push(NbtToken::Number, v.to_string()),
            Nbt::String(text) => line.string(text),
            // The bytes of an array are signed, as in the reference.
            Nbt::ByteArray(bytes) => array(&mut line, bytes, |byte| (*byte as i8).to_string()),
            Nbt::IntArray(values) => array(&mut line, values, i32::to_string),
            Nbt::List(items) => {
                let entries = items.iter().map(|item| (None, item));
                line = self.container(line, ("[", "]"), items.len(), entries);
            }
            Nbt::Compound(fields) => {
                let entries = fields.iter().map(|(name, v)| (Some(name.as_str()), v));
                line = self.container(line, ("{", "}"), fields.len(), entries);
            }
        }
        if more {
            line.push(NbtToken::Punctuation, ",");
        }
        self.lines.push(line);
    }

    /// Writes the entries of a container after its opening `line` and returns
    /// the closing line, still open for a comma.
    fn container<'a>(
        &mut self,
        mut line: NbtLine,
        (open, close): (&str, &str),
        len: usize,
        entries: impl Iterator<Item = (Option<&'a str>, &'a Nbt)>,
    ) -> NbtLine {
        if len == 0 {
            line.push(NbtToken::Punctuation, format!("{open}{close}"));
            return line;
        }
        let indent = line.indent;
        line.push(NbtToken::Hint, format!("({len})"));
        line.push(NbtToken::Punctuation, open);
        self.lines.push(line);
        for (index, (name, value)) in entries.enumerate() {
            if index == MAX_ENTRIES || self.lines.len() >= MAX_LINES {
                let mut rest = NbtLine::new(indent + 1);
                rest.push(NbtToken::Hint, left_out(len - index));
                self.lines.push(rest);
                break;
            }
            self.entry(indent + 1, name, value, index + 1 < len);
        }
        let mut end = NbtLine::new(indent);
        end.push(NbtToken::Punctuation, close);
        end
    }
}

/// Writes a number array on one line.
fn array<T>(line: &mut NbtLine, values: &[T], show: impl Fn(&T) -> String) {
    line.push(NbtToken::Hint, format!("({})", values.len()));
    line.push(NbtToken::Punctuation, "[");
    for (index, value) in values.iter().take(MAX_ARRAY_VALUES).enumerate() {
        if index > 0 {
            line.push(NbtToken::Punctuation, ", ");
        }
        line.push(NbtToken::Number, show(value));
    }
    if values.len() > MAX_ARRAY_VALUES {
        line.push(NbtToken::Punctuation, ", ");
        line.push(NbtToken::Hint, left_out(values.len() - MAX_ARRAY_VALUES));
    }
    line.push(NbtToken::Punctuation, "]");
}

/// The remark in place of `count` entries that are not shown.
fn left_out(count: usize) -> String {
    format!("... +{count}")
}

/// `text` on one line and no longer than [`MAX_STRING_CHARS`].
fn bounded(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_STRING_CHARS));
    for (index, c) in text.chars().enumerate() {
        if index == MAX_STRING_CHARS {
            out.push_str("...");
            break;
        }
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(nbt: Option<Vec<u8>>) -> ItemStack {
        ItemStack {
            item_id: 377,
            stack_size: 1,
            damage: 0,
            nbt,
        }
    }

    fn tagged(fields: Vec<(&str, Nbt)>) -> ItemStack {
        let fields = fields.into_iter().map(|(k, v)| (k.into(), v)).collect();
        stack(Nbt::Compound(fields).to_root_bytes())
    }

    /// The view as text, two spaces per level.
    fn text(stack: &ItemStack) -> Vec<String> {
        nbt_lines(stack)
            .iter()
            .map(|line| {
                let spans: String = line.spans.iter().map(|(_, s)| s.as_str()).collect();
                "  ".repeat(line.indent) + &spans
            })
            .collect()
    }

    #[test]
    fn a_stack_without_a_tag_shows_its_three_fields() {
        assert_eq!(
            text(&stack(None)),
            [
                "id: 'minecraft:blaze_powder', #377",
                "Damage: 0,",
                "Count: 1"
            ]
        );
    }

    #[test]
    fn an_unknown_item_shows_its_number() {
        let unknown = ItemStack {
            item_id: 32_000,
            ..stack(None)
        };
        assert_eq!(text(&unknown)[0], "id: 32000,");
    }

    #[test]
    fn a_nested_tag_is_indented_with_counts_and_raw_formatting_codes() {
        let lore = Nbt::List(vec![
            Nbt::String("§7Author".into()),
            Nbt::String(String::new()),
        ]);
        let display = Nbt::Compound(vec![
            ("Lore".into(), lore),
            ("Name".into(), Nbt::String("§cSparky".into())),
        ]);
        let item = tagged(vec![("display", display), ("HideFlags", Nbt::Int(2))]);
        assert_eq!(
            text(&item)[2..],
            [
                "Count: 1,",
                "tag: (2){",
                "  display: (2){",
                "    Lore: (2)[",
                "      '§7Author',",
                "      ''",
                "    ],",
                "    Name: '§cSparky'",
                "  },",
                "  HideFlags: 2",
                "}",
            ]
        );
    }

    #[test]
    fn empty_containers_and_arrays_stay_on_one_line() {
        let item = tagged(vec![
            ("a", Nbt::List(Vec::new())),
            ("b", Nbt::Compound(Vec::new())),
            ("c", Nbt::ByteArray(vec![1, 255])),
            ("d", Nbt::IntArray(vec![0; MAX_ARRAY_VALUES + 5])),
        ]);
        let lines = text(&item);
        assert_eq!(lines[4..7], ["  a: [],", "  b: {},", "  c: (2)[1, -1],"]);
        assert!(lines[7].ends_with(", ... +5]"), "{}", lines[7]);
    }

    #[test]
    fn a_tag_that_does_not_parse_is_an_error_line() {
        let lines = nbt_lines(&stack(Some(vec![10, 0])));
        let last = lines.last().expect("the tag line");
        assert_eq!(last.spans.last().map(|(t, _)| *t), Some(NbtToken::Error));
    }

    #[test]
    fn long_strings_and_line_breaks_stay_on_one_bounded_line() {
        assert_eq!(bounded("a\nb"), "a\\nb");
        let long = bounded(&"é".repeat(MAX_STRING_CHARS + 1));
        assert_eq!(long.chars().count(), MAX_STRING_CHARS + 3);
        assert!(long.ends_with("..."));
    }

    #[test]
    fn big_containers_say_how_much_they_left_out() {
        let list = Nbt::List(vec![Nbt::Byte(0); MAX_ENTRIES + 7]);
        let lines = text(&tagged(vec![("l", list)]));
        assert!(lines.contains(&"    ... +7".to_owned()));
    }

    #[test]
    fn nested_containers_cannot_multiply_past_the_line_limit() {
        let row = Nbt::List(vec![Nbt::Byte(0); 100]);
        let grid = Nbt::List(vec![row; 100]);
        let lines = nbt_lines(&tagged(vec![("g", grid)]));
        // Each open level still adds its remark and its closing bracket.
        assert!(lines.len() < MAX_LINES + 10, "{}", lines.len());
    }
}
