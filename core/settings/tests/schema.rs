// The schema against the programs themselves: Every key their own types read
// has a control of its kind and no control is without its key, every action
// is told, what an entry needs is what its program refuses it without, and
// every word of a choice is one its program takes.

use std::collections::BTreeMap;

use serde::de::value::{Error, SeqDeserializer, StrDeserializer};
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, forward_to_deserialize_any};
use settings::doc::{self, Change, Step};
use settings::schema::{ACTIONS, Control, Entry, File, Key, NEEDED, TABLES, Table, shown, typed};
use toml::Value;

// What a type is read from, as serde asks for it.
#[derive(Debug, Default)]
enum Kind {
    #[default]
    Unread,
    Toggle,
    Whole,
    Number,
    Text,
    // More than one kind, told apart by what is there.
    Any,
    List(Box<Kind>),
    Table(BTreeMap<&'static str, Kind>),
}

// A type read from nothing: Each part of it is given the least it takes, and
// what it asked for is put down.
struct Probe<'a> {
    kind: &'a mut Kind,
    name: &'static str,
}

impl<'de> Deserializer<'de> for Probe<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.kind = Kind::Any;
        if self.name == "size" { visitor.visit_seq(SeqDeserializer::new(["0", "0"].into_iter())) } else { visitor.visit_borrowed_str("0") }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.kind = Kind::Toggle;
        visitor.visit_bool(false)
    }

    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.kind = Kind::Whole;
        visitor.visit_u32(0)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.kind = Kind::Number;
        visitor.visit_f64(0.0)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        *self.kind = Kind::Text;
        visitor.visit_borrowed_str("0")
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_some(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let mut of = Kind::Unread;
        let value = visitor.visit_seq(One(Some(&mut of)))?;
        *self.kind = Kind::List(Box::new(of));
        Ok(value)
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        let mut keys = BTreeMap::new();
        let value = visitor.visit_map(Fields { left: fields.iter(), keys: &mut keys })?;
        *self.kind = Kind::Table(keys);
        Ok(value)
    }

    forward_to_deserialize_any! {
        i8 i16 i32 i64 i128 u8 u16 u64 u128 f32 char bytes byte_buf unit unit_struct newtype_struct tuple tuple_struct map enum
        identifier ignored_any
    }
}

// A list of one item.
struct One<'a>(Option<&'a mut Kind>);

impl<'de> SeqAccess<'de> for One<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        self.0.take().map(|kind| seed.deserialize(Probe { kind, name: "" })).transpose()
    }
}

// Every field of a struct, one after another.
struct Fields<'a> {
    left: std::slice::Iter<'static, &'static str>,
    keys: &'a mut BTreeMap<&'static str, Kind>,
}

impl<'de> MapAccess<'de> for Fields<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        let Some(name) = self.left.as_slice().first() else {
            return Ok(None);
        };
        let name: StrDeserializer<Error> = name.into_deserializer();
        seed.deserialize(name).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        let name = self.left.next().expect("a value after its key");
        seed.deserialize(Probe { kind: self.keys.entry(name).or_default(), name })
    }
}

fn kind_of<'de, T: Deserialize<'de>>() -> Kind {
    let mut kind = Kind::Unread;
    T::deserialize(Probe { kind: &mut kind, name: "" }).expect("the type, from the least it takes");
    kind
}

fn same(kind: &Kind, control: &Control, at: &str) {
    match (control, kind) {
        (Control::Toggle, Kind::Toggle) | (Control::Whole, Kind::Whole) | (Control::Number(..), Kind::Number) => {}
        (Control::Text | Control::Colour | Control::Choice(_) | Control::KeyName, Kind::Text) => {}
        (Control::Position | Control::Size | Control::NameOrIndex, Kind::Any) => {}
        (Control::Several(_), Kind::List(of)) => assert!(matches!(**of, Kind::Text), "{at} is a list of {of:?}"),
        (Control::List(_, item), Kind::List(of)) => same(of, item, at),
        (Control::Entries(entry), Kind::List(of)) => same_keys(of, entry.keys, at),
        (Control::Keys(keys), _) => same_keys(kind, keys, at),
        _ => panic!("{at} is read as {kind:?}, which its control is not"),
    }
}

fn same_keys(kind: &Kind, keys: &[Key], at: &str) {
    let Kind::Table(read) = kind else { panic!("{at} is no table but {kind:?}") };
    let mut left: Vec<&str> = read.keys().copied().collect();
    for key in keys {
        let kind = read.get(key.name).unwrap_or_else(|| panic!("{at}.{}: A control with no key", key.name));
        same(kind, &key.control, &format!("{at}.{}", key.name));
        left.retain(|name| *name != key.name);
    }
    assert!(left.is_empty(), "{at}: Keys with no control, {left:?}");
}

#[test]
fn every_key_has_a_control_and_every_control_a_key() {
    let read = [
        (File::Settings, kind_of::<demiurge_core::config::Config>()),
        (File::Cherrypie, kind_of::<cherrypie::config::Config>()),
        (File::Abraxas, kind_of::<abraxas::config::ConfigToml>()),
    ];
    for (file, kind) in &read {
        let Kind::Table(top) = kind else { panic!("{} is {kind:?}", file.name()) };
        let named: Vec<&str> = TABLES.iter().filter(|table| table.file == *file).map(|table| table.name).collect();
        for table in TABLES.iter().filter(|table| table.file == *file) {
            let mut parts = table.name.split('.');
            let first = parts.next().and_then(|part| top.get(part));
            let of = parts.fold(first, |kind, part| if let Some(Kind::Table(keys)) = kind { keys.get(part) } else { None });
            same(of.unwrap_or_else(|| panic!("{}: A table {} does not read", table.name, file.name())), &table.control, table.name);
        }
        // A table with a table of its own in the side is only over those.
        for (name, kind) in top.iter().filter(|(name, _)| !named.contains(name)) {
            let Kind::Table(under) = kind else { panic!("{name} is in no table") };
            let missing: Vec<&&str> = under.keys().filter(|key| !named.contains(&format!("{name}.{key}").as_str())).collect();
            assert!(missing.is_empty(), "{name}: Not in the side, {missing:?}");
        }
    }
}

#[test]
fn every_action_is_told() {
    let mut told: Vec<&str> = ACTIONS.iter().map(|(name, _)| *name).collect();
    let mut known = demiurge_core::keys::ACTIONS.to_vec();
    told.sort_unstable();
    known.sort_unstable();
    assert_eq!(told, known);
    assert!(ACTIONS.iter().all(|(_, does)| !does.is_empty()));
}

// A program's word on a file.
fn taken(file: File, text: &str) -> Result<(), String> {
    match file {
        File::Settings => demiurge_core::config::parse(text).map(drop),
        File::Cherrypie => cherrypie::config::parse(text).and_then(|rules| cherrypie::rules::compile(&rules).map(drop)),
        File::Abraxas => abraxas::config::parse(text).map(drop),
    }
}

// What a key takes, as it would be typed.
fn sample(key: &Key) -> Vec<Value> {
    let texts: Vec<String> = match key.control {
        Control::Toggle => return vec![Value::Boolean(true)],
        Control::Several(words) => return vec![Value::Array(words.iter().map(|word| Value::String(word.to_string())).collect())],
        Control::List(_, Control::Choice(words)) => return words.iter().map(|(word, _)| Value::Array(vec![Value::String(word.to_string())])).collect(),
        Control::List(..) => return vec![Value::Array(vec![Value::String("A".into())])],
        Control::Entries(_) | Control::Keys(_) => return Vec::new(),
        Control::Choice(words) => words.iter().map(|(word, _)| word.to_string()).collect(),
        Control::Whole => vec!["0".into(), "42".into()],
        Control::Number(least, most) => vec![format!("{}", (least + most) / 2.0)],
        Control::Text => vec!["1".into()],
        Control::Colour => vec!["#4A4881".into(), "4a4881".into()],
        Control::KeyName => vec!["Return".into(), "0xff09".into(), "a".into()],
        Control::Position => vec!["center".into(), "10, 20".into(), "\"10\", \"20\"".into(), "25%, 50%".into(), "10,50%".into()],
        Control::Size => vec!["800, 600".into(), "60%, 70%".into()],
        Control::NameOrIndex => vec!["2".into(), "\"2\"".into(), "Z".into()],
    };
    texts.iter().map(|text| typed(&key.control, text).unwrap_or_else(|what| panic!("{}: '{text}' is not {what}", key.name))).collect()
}

// The least an entry is: What it needs, and for a rule, which needs any one
// of its matchers, that.
fn least(table: &Table, entry: &Entry, but: &str) -> Value {
    let needs = entry.keys.iter().filter(|key| key.name != but && (key.unset == NEEDED || table.name == "rule" && key.name == "class"));
    Value::Table(needs.map(|key| (key.name.to_string(), if key.name == "action" { Value::String("lock".into()) } else { sample(key).swap_remove(0) })).collect())
}

fn set(text: &str, path: Vec<Step>, value: Value) -> String {
    doc::apply(text, &Change::Set(path, value)).expect("the key set")
}

#[test]
fn what_a_control_gives_is_what_its_program_takes() {
    for table in TABLES {
        // The file with what of the table the program needs in it.
        let (mut text, keys, at) = match table.control {
            Control::Keys(keys) => (String::new(), keys, table.path()),
            Control::Entries(entry) => {
                let text = doc::apply("", &Change::Insert(table.path(), 0, least(table, entry, ""))).unwrap();
                let mut at = table.path();
                at.push(Step::At(0));
                assert_eq!(taken(table.file, &text), Ok(()), "the least {} is:\n{text}", entry.item);
                // Without one of those it is refused, or left out.
                for key in entry.keys.iter().filter(|key| key.unset == NEEDED) {
                    let without = doc::apply("", &Change::Insert(table.path(), 0, least(table, entry, key.name))).unwrap();
                    assert!(taken(table.file, &without).is_err(), "{} is needed, and was not missed:\n{without}", key.name);
                }
                (text, entry.keys, at)
            }
            _ => panic!("{} is neither keys nor entries", table.name),
        };
        if table.file == File::Abraxas {
            for key in keys {
                text = set(&text, [table.path(), vec![Step::Key(key.name)]].concat(), sample(key).swap_remove(0));
            }
        }
        for key in keys.iter().filter(|key| key.name != "separator") {
            for value in sample(key) {
                let mut on = text.clone();
                // Actions that take something are given it.
                let args = match value.as_str() {
                    Some("spawn" | "view_tag" | "move_to_tag") if key.name == "action" => "1",
                    _ => "",
                };
                if !args.is_empty() {
                    on = set(&on, [at.clone(), vec![Step::Key("args")]].concat(), Value::String(args.into()));
                }
                // A modifier bound alone takes no mods, and a tag is one there is.
                let on = set(&on, [at.clone(), vec![Step::Key(key.name)]].concat(), if key.name == "tag" { Value::String("1".into()) } else { value });
                assert_eq!(taken(table.file, &on), Ok(()), "{}.{}:\n{on}", table.name, key.name);
            }
        }
    }
}

#[test]
fn what_a_key_cannot_be_given_is_told() {
    let refused = |control: Control, text: &str| typed(&control, text).expect_err(text);
    assert_eq!(refused(Control::Whole, "-1"), "a whole number, 0 or more");
    assert_eq!(refused(Control::Whole, "4.5"), "a whole number, 0 or more");
    assert_eq!(refused(Control::Number(1.0, 4.0), "5"), "a number from 1.0 to 4.0");
    assert_eq!(refused(Control::Number(1.0, 4.0), "NaN"), "a number from 1.0 to 4.0");
    assert_eq!(refused(Control::Colour, "red"), "a color as #RRGGBB");
    assert_eq!(refused(Control::KeyName, "Retrun"), "a key's name, which 'Retrun' is not");
    assert_eq!(refused(Control::Position, "middle"), "a place's name, or x, y in pixels or percentages");
    assert_eq!(refused(Control::Size, "-5, 10"), "a width and a height, in pixels or percentages");
    // An index is told from a name that reads as one by its quotes.
    assert_eq!(typed(&Control::NameOrIndex, "2"), Ok(Value::Integer(2)));
    assert_eq!(typed(&Control::NameOrIndex, "\"2\""), Ok(Value::String("2".into())));
    // So is a place on the monitor from one on the layout of them all, as
    // it is typed and as it is shown.
    let on_monitor = Value::Array(vec![Value::String("10".into()), Value::String("20".into())]);
    assert_eq!(shown(&Control::Position, &on_monitor), "\"10\", \"20\"");
    assert_eq!(typed(&Control::Position, "\"10\", \"20\""), Ok(on_monitor));
    assert_eq!(typed(&Control::Position, "10, 20"), Ok(Value::Array(vec![Value::Integer(10), Value::Integer(20)])));
    assert_eq!(typed(&Control::Position, "10, 20%"), Ok(Value::Array(vec![Value::String("10".into()), Value::String("20%".into())])));
}
