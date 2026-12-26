//! A light rendering of a serialisable value, shaped as `serde_json::Value`
//! (CLOUD-2904).
//!
//! THE POLICY AST'S RENDERING, WITHOUT ITS ALLOCATIONS. Batten's readings of a
//! loaded module (the guard, the miscompile refusals, `describe`) walk the
//! regorus AST as `serde_json::to_value` renders it. That rendering was 47.5M
//! instructions of a 155M cold policy load, and dropping it another 11.8M:
//! every struct field became an owned `String` key in a `BTreeMap`. Here a
//! struct's field names stay the `&'static str` serde hands over, and an object
//! is a sorted vector.
//!
//! **The same document, read the same way.** Encoding follows
//! `serde_json::to_value` exactly (externally tagged enums, `None` as null,
//! newtype structs transparent), and an object's entries are ordered by key, as
//! `serde_json`'s `BTreeMap`-backed map iterates them in this build (no
//! `preserve_order`), so a walk that stops at its FIRST match stops where it did.
//! `a_rendering_is_the_json_rendering` proves the two equal over the committed
//! modules' ASTs.

use std::borrow::Cow;

use serde::ser::{self, Serialize};

/// One rendered value.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Node>),
    Object(Map),
}

/// A number, kept in the representation serde handed over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Unsigned(u64),
    Signed(i64),
    Float(f64),
}

/// An object's entries, ordered by key.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Map(Vec<(Cow<'static, str>, Node)>);

impl Map {
    fn from_entries(mut entries: Vec<(Cow<'static, str>, Node)>) -> Self {
        // Stable, so a repeated key keeps serde_json's last-insert-wins by
        // keeping only the last of each run.
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        // A repeated key is the rare case (an AST object never has one), so
        // the sorted vector is the map unless two neighbours share a key.
        if !entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Self(entries);
        }
        let mut deduped: Vec<(Cow<'static, str>, Node)> = Vec::with_capacity(entries.len());
        for entry in entries {
            match deduped.last_mut() {
                Some(last) if last.0 == entry.0 => *last = entry,
                _ => deduped.push(entry),
            }
        }
        Self(deduped)
    }

    /// The value under `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.0
            .binary_search_by(|(k, _)| k.as_ref().cmp(key))
            .ok()
            .map(|at| &self.0[at].1)
    }

    /// Whether `key` is present.
    #[must_use]
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// The values, in key order.
    pub fn values(&self) -> impl Iterator<Item = &Node> {
        self.0.iter().map(|(_, value)| value)
    }

    /// The keys, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_ref())
    }

    /// The entries, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Node)> {
        self.0.iter().map(|(key, value)| (key.as_ref(), value))
    }

    /// How many entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'a> IntoIterator for &'a Map {
    type Item = (&'a str, &'a Node);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (Cow<'static, str>, Node)>,
        fn(&'a (Cow<'static, str>, Node)) -> (&'a str, &'a Node),
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(key, value)| (key.as_ref(), value))
    }
}

impl From<&batten_facts::json::Value> for Node {
    /// A `serde_json` document as a rendering: what a case builds with `json!`.
    fn from(value: &batten_facts::json::Value) -> Self {
        match value {
            batten_facts::json::Value::Null => Self::Null,
            batten_facts::json::Value::Bool(b) => Self::Bool(*b),
            batten_facts::json::Value::Number(n) => n.as_u64().map_or_else(
                || {
                    n.as_i64().map_or_else(
                        || float(n.as_f64().unwrap_or(f64::NAN)),
                        |i| Self::Number(Number::Signed(i)),
                    )
                },
                |u| Self::Number(Number::Unsigned(u)),
            ),
            batten_facts::json::Value::String(s) => Self::String(s.clone()),
            batten_facts::json::Value::Array(items) => {
                Self::Array(items.iter().map(Self::from).collect())
            }
            batten_facts::json::Value::Object(map) => Self::Object(Map::from_entries(
                map.iter()
                    .map(|(key, value)| (Cow::Owned(key.clone()), Self::from(value)))
                    .collect(),
            )),
        }
    }
}

impl Node {
    /// `value`, rendered.
    ///
    /// # Errors
    ///
    /// Whatever `value`'s own `Serialize` raises.
    pub fn of<T: Serialize + ?Sized>(value: &T) -> Result<Self, Error> {
        value.serialize(Serializer)
    }

    /// The value under `key`, when this is an object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&Vec<Self>> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// As `serde_json::Value::as_u64`: a non-negative integer.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(Number::Unsigned(n)) => Some(*n),
            Self::Number(Number::Signed(n)) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    /// As `serde_json::Value::as_i64`.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(Number::Unsigned(n)) => i64::try_from(*n).ok(),
            Self::Number(Number::Signed(n)) => Some(*n),
            _ => None,
        }
    }

    /// The same value as a `serde_json::Value`: the equivalence proof's, and
    /// [`crate::policy::tests_only_change`]'s rule comparison.
    #[must_use]
    pub fn to_json(&self) -> batten_facts::json::Value {
        match self {
            Self::Null => batten_facts::json::Value::Null,
            Self::Bool(value) => batten_facts::json::Value::Bool(*value),
            Self::Number(Number::Unsigned(n)) => batten_facts::json::Value::from(*n),
            Self::Number(Number::Signed(n)) => batten_facts::json::Value::from(*n),
            Self::Number(Number::Float(n)) => batten_facts::json::Number::from_f64(*n).map_or(
                batten_facts::json::Value::Null,
                batten_facts::json::Value::Number,
            ),
            Self::String(text) => batten_facts::json::Value::String(text.clone()),
            Self::Array(items) => {
                batten_facts::json::Value::Array(items.iter().map(Self::to_json).collect())
            }
            Self::Object(map) => batten_facts::json::Value::Object(
                map.iter()
                    .map(|(key, value)| (key.to_owned(), value.to_json()))
                    .collect(),
            ),
        }
    }
}

/// A value that would not render: what its `Serialize` raised.
#[derive(Debug)]
pub struct Error(String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// Renders into a [`Node`], as `serde_json::value::Serializer` renders into a
/// `Value`.
struct Serializer;

fn float(value: f64) -> Node {
    // serde_json renders a non-finite float as null.
    if value.is_finite() {
        Node::Number(Number::Float(value))
    } else {
        Node::Null
    }
}

fn tagged(variant: &'static str, value: Node) -> Node {
    Node::Object(Map(vec![(Cow::Borrowed(variant), value)]))
}

impl ser::Serializer for Serializer {
    type Ok = Node;
    type Error = Error;
    type SerializeSeq = Seq;
    type SerializeTuple = Seq;
    type SerializeTupleStruct = Seq;
    type SerializeTupleVariant = TaggedSeq;
    type SerializeMap = Object;
    type SerializeStruct = Object;
    type SerializeStructVariant = TaggedObject;

    fn serialize_bool(self, v: bool) -> Result<Node, Error> {
        Ok(Node::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> Result<Node, Error> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i16(self, v: i16) -> Result<Node, Error> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i32(self, v: i32) -> Result<Node, Error> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i64(self, v: i64) -> Result<Node, Error> {
        // serde_json stores a non-negative signed integer as unsigned.
        Ok(Node::Number(
            u64::try_from(v).map_or(Number::Signed(v), Number::Unsigned),
        ))
    }
    fn serialize_u8(self, v: u8) -> Result<Node, Error> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u16(self, v: u16) -> Result<Node, Error> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u32(self, v: u32) -> Result<Node, Error> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u64(self, v: u64) -> Result<Node, Error> {
        Ok(Node::Number(Number::Unsigned(v)))
    }
    fn serialize_f32(self, v: f32) -> Result<Node, Error> {
        Ok(float(f64::from(v)))
    }
    fn serialize_f64(self, v: f64) -> Result<Node, Error> {
        Ok(float(v))
    }
    fn serialize_char(self, v: char) -> Result<Node, Error> {
        Ok(Node::String(v.to_string()))
    }
    fn serialize_str(self, v: &str) -> Result<Node, Error> {
        Ok(Node::String(v.to_owned()))
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Node, Error> {
        Ok(Node::Array(
            v.iter()
                .map(|b| Node::Number(Number::Unsigned(u64::from(*b))))
                .collect(),
        ))
    }
    fn serialize_none(self) -> Result<Node, Error> {
        Ok(Node::Null)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Node, Error> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Node, Error> {
        Ok(Node::Null)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Node, Error> {
        Ok(Node::Null)
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Node, Error> {
        Ok(Node::String(variant.to_owned()))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Node, Error> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Node, Error> {
        Ok(tagged(variant, value.serialize(self)?))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Seq, Error> {
        Ok(Seq(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> Result<Seq, Error> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Seq, Error> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<TaggedSeq, Error> {
        Ok(TaggedSeq(variant, Vec::with_capacity(len)))
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Object, Error> {
        Ok(Object(Vec::with_capacity(len.unwrap_or(0)), None))
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<Object, Error> {
        Ok(Object(Vec::with_capacity(len), None))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<TaggedObject, Error> {
        Ok(TaggedObject(variant, Vec::with_capacity(len)))
    }
}

pub(crate) struct Seq(Vec<Node>);

impl ser::SerializeSeq for Seq {
    type Ok = Node;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.0.push(value.serialize(Serializer)?);
        Ok(())
    }
    fn end(self) -> Result<Node, Error> {
        Ok(Node::Array(self.0))
    }
}

impl ser::SerializeTuple for Seq {
    type Ok = Node;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Node, Error> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for Seq {
    type Ok = Node;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Node, Error> {
        ser::SerializeSeq::end(self)
    }
}

pub(crate) struct TaggedSeq(&'static str, Vec<Node>);

impl ser::SerializeTupleVariant for TaggedSeq {
    type Ok = Node;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.1.push(value.serialize(Serializer)?);
        Ok(())
    }
    fn end(self) -> Result<Node, Error> {
        Ok(tagged(self.0, Node::Array(self.1)))
    }
}

/// An object under construction, with a map key awaiting its value.
pub(crate) struct Object(Vec<(Cow<'static, str>, Node)>, Option<String>);

/// A map key, rendered as `serde_json` renders one: a string, or a number or
/// bool written out as its text.
fn key_text<T: Serialize + ?Sized>(key: &T) -> Result<String, Error> {
    match key.serialize(Serializer)? {
        Node::String(text) => Ok(text),
        Node::Bool(value) => Ok(value.to_string()),
        Node::Number(Number::Unsigned(n)) => Ok(n.to_string()),
        Node::Number(Number::Signed(n)) => Ok(n.to_string()),
        Node::Number(Number::Float(n)) => Ok(n.to_string()),
        _ => Err(Error(String::from("key must be a string"))),
    }
}

impl ser::SerializeMap for Object {
    type Ok = Node;
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.1 = Some(key_text(key)?);
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .1
            .take()
            .ok_or_else(|| Error(String::from("a map value with no key")))?;
        self.0.push((Cow::Owned(key), value.serialize(Serializer)?));
        Ok(())
    }
    fn end(self) -> Result<Node, Error> {
        Ok(Node::Object(Map::from_entries(self.0)))
    }
}

impl ser::SerializeStruct for Object {
    type Ok = Node;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.0
            .push((Cow::Borrowed(key), value.serialize(Serializer)?));
        Ok(())
    }
    fn end(self) -> Result<Node, Error> {
        Ok(Node::Object(Map::from_entries(self.0)))
    }
}

pub(crate) struct TaggedObject(&'static str, Vec<(Cow<'static, str>, Node)>);

impl ser::SerializeStructVariant for TaggedObject {
    type Ok = Node;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.1
            .push((Cow::Borrowed(key), value.serialize(Serializer)?));
        Ok(())
    }
    fn end(self) -> Result<Node, Error> {
        Ok(tagged(self.0, Node::Object(Map::from_entries(self.1))))
    }
}
