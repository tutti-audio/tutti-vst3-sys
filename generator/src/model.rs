// Adapted from `com-scrape` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah Johnston,
// MIT OR Apache-2.0; see NOTICE. Changes: bit-field runs, layouts and values that vary per target,
// and the merge of the models parsed for each target.

//! The model of the parsed headers, and the merge of one model per target into a single one.
//!
//! The headers are parsed once per target. What the targets may disagree on is the layout of a
//! record, the underlying type of an enum, and the value of a constant; each is kept as
//! [`Variants`], the values with the targets that have them. Everything else must be identical
//! and [`Namespace::merge`] fails, naming the item, when it is not.

use std::collections::BTreeMap;

/// An index into [`crate::targets::TARGETS`].
pub type TargetId = usize;

/// The values a property takes over the targets: each distinct value with the targets that have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Variants<T> {
    groups: Vec<(Vec<TargetId>, T)>,
}

impl<T: Clone> Variants<T> {
    pub fn single(target: TargetId, value: T) -> Variants<T> {
        Variants {
            groups: vec![(vec![target], value)],
        }
    }

    pub fn groups(&self) -> &[(Vec<TargetId>, T)] {
        &self.groups
    }

    /// Adds the values of `other`. A value joins the first group `merge` accepts it into
    /// (`merge` may update the group's value); otherwise it opens a group.
    fn absorb(&mut self, other: Variants<T>, merge: impl Fn(&mut T, T) -> Result<(), String>) {
        for (targets, value) in other.groups {
            let mut joined = false;
            for group in &mut self.groups {
                let mut candidate = group.1.clone();
                if merge(&mut candidate, value.clone()).is_ok() {
                    group.1 = candidate;
                    group.0.extend(&targets);
                    joined = true;
                    break;
                }
            }
            if !joined {
                self.groups.push((targets, value));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Namespace {
    pub children: BTreeMap<String, Namespace>,
    pub typedefs: Vec<Typedef>,
    pub records: Vec<Record>,
    pub extern_records: Vec<ExternRecord>,
    pub constants: Vec<Constant>,
}

impl Namespace {
    pub fn new() -> Namespace {
        Namespace {
            children: BTreeMap::new(),
            typedefs: Vec::new(),
            records: Vec::new(),
            extern_records: Vec::new(),
            constants: Vec::new(),
        }
    }

    /// Orders every list by name, so the output does not depend on the order clang visits in.
    pub fn sort(&mut self) {
        self.typedefs.sort_by(|a, b| a.name.cmp(&b.name));
        self.records.sort_by(|a, b| a.name.cmp(&b.name));
        self.extern_records.sort_by(|a, b| a.name.cmp(&b.name));
        self.constants.sort_by(|a, b| a.name.cmp(&b.name));

        for typedef in &mut self.typedefs {
            typedef.inner.sort();
        }

        for record in &mut self.records {
            record.inner.sort();
        }

        for child in self.children.values_mut() {
            child.sort();
        }

        // A namespace the headers open but that holds nothing the bindings keep (on some targets
        // the standard library lets more of the headers in) is no namespace.
        self.children.retain(|_, child| !child.is_empty());
    }

    pub fn is_empty(&self) -> bool {
        self.typedefs.is_empty()
            && self.records.is_empty()
            && self.constants.is_empty()
            && self.children.values().all(|child| child.is_empty())
    }

    /// Merges the model parsed for another target into this one.
    pub fn merge(&mut self, other: Namespace) -> Result<(), String> {
        if !self.children.keys().eq(other.children.keys()) {
            return Err(format!(
                "the namespaces differ between targets: {:?} against {:?}",
                self.children.keys().collect::<Vec<_>>(),
                other.children.keys().collect::<Vec<_>>()
            ));
        }
        for (name, child) in other.children {
            let own = self.children.get_mut(&name).unwrap();
            own.merge(child).map_err(|e| format!("{name}::{e}"))?;
        }

        same_names(&self.typedefs, &other.typedefs, |t| &t.name, "typedefs")?;
        for (own, other) in self.typedefs.iter_mut().zip(other.typedefs) {
            let name = own.name.clone();
            own.merge(other).map_err(|e| format!("{name}: {e}"))?;
        }

        same_names(&self.records, &other.records, |r| &r.name, "records")?;
        for (own, other) in self.records.iter_mut().zip(other.records) {
            let name = own.name.clone();
            own.merge(other).map_err(|e| format!("{name}: {e}"))?;
        }

        same_names(
            &self.extern_records,
            &other.extern_records,
            |r| &r.name,
            "opaque records",
        )?;

        same_names(&self.constants, &other.constants, |c| &c.name, "constants")?;
        for (own, other) in self.constants.iter_mut().zip(other.constants) {
            own.value.absorb(other.value, |a, b| {
                a.0.merge(b.0)?;
                if a.1 == b.1 {
                    Ok(())
                } else {
                    Err("values differ".to_string())
                }
            });
        }

        Ok(())
    }
}

fn same_names<T>(a: &[T], b: &[T], name: impl Fn(&T) -> &String, what: &str) -> Result<(), String> {
    if a.iter().map(&name).eq(b.iter().map(&name)) {
        Ok(())
    } else {
        let only_a: Vec<_> = a
            .iter()
            .map(&name)
            .filter(|n| !b.iter().any(|x| name(x) == *n))
            .collect();
        let only_b: Vec<_> = b
            .iter()
            .map(&name)
            .filter(|n| !a.iter().any(|x| name(x) == *n))
            .collect();
        Err(format!(
            "the {what} differ between targets: only in the first {only_a:?}, only in the other {only_b:?}"
        ))
    }
}

/// A typedef or an enum. `type_` is the aliased type, or the enum's underlying type.
#[derive(Clone, Debug, PartialEq)]
pub struct Typedef {
    pub name: String,
    pub type_: Variants<Type>,
    pub inner: Namespace,
}

impl Typedef {
    fn merge(&mut self, other: Typedef) -> Result<(), String> {
        self.inner.merge(other.inner)?;
        self.type_.absorb(other.type_, |a, b| a.merge(b));
        // A scalar may differ per target (an enum's underlying type); a record may not.
        if self.type_.groups.len() > 1 && self.type_.groups.iter().any(|g| g.1.has_record()) {
            return Err("an aliased record differs between targets".to_string());
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum RecordKind {
    Struct,
    Union,
}

/// The layout clang gives a record on one target.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub size: usize,
    pub align: usize,
    /// The byte offset of each of the record's `fields`, in order (not of the vtable pointer).
    pub offsets: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub name: String,
    pub kind: RecordKind,
    pub fields: Vec<Field>,
    pub bases: Vec<Base>,
    pub virtual_methods: Vec<Method>,
    pub emit_interface_trait: bool,
    pub inner: Namespace,
    pub layout: Variants<Layout>,
}

impl Record {
    /// Whether the record is a COM interface: it declares virtual methods or derives from a
    /// record that does.
    pub fn is_interface(&self) -> bool {
        !self.virtual_methods.is_empty() || !self.bases.is_empty()
    }

    fn merge(&mut self, other: Record) -> Result<(), String> {
        if self.kind != other.kind
            || self.bases != other.bases
            || self.emit_interface_trait != other.emit_interface_trait
        {
            return Err("the kind or bases differ between targets".to_string());
        }

        if self.fields.len() != other.fields.len() {
            return Err("the fields differ between targets".to_string());
        }
        for (own, other) in self.fields.iter_mut().zip(other.fields) {
            if own.name != other.name {
                return Err(format!("field {} differs between targets", own.name));
            }
            match (&mut own.kind, other.kind) {
                (FieldKind::Plain(a), FieldKind::Plain(b)) => {
                    a.merge(b).map_err(|e| format!("field {}: {e}", own.name))?
                }
                (FieldKind::Bits(a), FieldKind::Bits(b)) if *a == b => {}
                _ => return Err(format!("field {} differs between targets", own.name)),
            }
        }

        if self.virtual_methods.len() != other.virtual_methods.len() {
            return Err("the virtual methods differ between targets".to_string());
        }
        for (own, other) in self.virtual_methods.iter_mut().zip(other.virtual_methods) {
            own.merge(other)?;
        }

        self.inner.merge(other.inner)?;

        self.layout.absorb(other.layout, |a, b| {
            if *a == b {
                Ok(())
            } else {
                Err("layouts differ".to_string())
            }
        });
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternRecord {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub name: String,
    pub bases: Vec<Base>,
    pub emit_interface_trait: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The Rust name: the C++ name, or `__field{n}` for an anonymous member and `__bits{n}` for
    /// the storage of a run of bit-fields.
    pub name: String,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Plain(Type),
    /// A run of bit-fields, stored as bytes (little-endian bit order, as on every supported target).
    Bits(BitRun),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BitRun {
    /// The size of the storage, in bytes.
    pub bytes: usize,
    pub fields: Vec<BitField>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BitField {
    pub name: String,
    /// The declared (unsigned integer) type, which the accessors take and return.
    pub type_: Type,
    /// The offset of the least significant bit from the start of the storage.
    pub offset: usize,
    pub width: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Method {
    pub name: String,
    pub arguments: Vec<Argument>,
    pub result_type: Type,
}

impl Method {
    fn merge(&mut self, other: Method) -> Result<(), String> {
        if self.name != other.name || self.arguments.len() != other.arguments.len() {
            return Err(format!("method {} differs between targets", self.name));
        }
        for (own, other) in self.arguments.iter_mut().zip(other.arguments) {
            if own.name != other.name {
                return Err(format!("method {} differs between targets", self.name));
            }
            own.type_
                .merge(other.type_)
                .map_err(|e| format!("method {}: {e}", self.name))?;
        }
        self.result_type
            .merge(other.result_type)
            .map_err(|e| format!("method {}: {e}", self.name))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    pub name: String,
    pub type_: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Constant {
    pub name: String,
    pub value: Variants<(Type, Value)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Void,
    Bool,
    Char,
    UChar,
    UShort,
    UInt,
    ULong,
    ULongLong,
    SChar,
    Short,
    Int,
    Long,
    LongLong,
    Unsigned(usize),
    Signed(usize),
    Float,
    Double,
    Pointer { is_const: bool, pointee: Box<Type> },
    Reference { is_const: bool, pointee: Box<Type> },
    Record(String),
    UnnamedRecord(Box<Record>),
    Typedef(String),
    Array(usize, Box<Type>),
}

impl Type {
    fn has_record(&self) -> bool {
        match self {
            Type::UnnamedRecord(_) => true,
            Type::Pointer { pointee, .. } | Type::Reference { pointee, .. } => pointee.has_record(),
            Type::Array(_, element) => element.has_record(),
            _ => false,
        }
    }

    /// Merges the same type parsed for another target: they must be the same type, and the
    /// layouts of the unnamed records inside are merged.
    pub fn merge(&mut self, other: Type) -> Result<(), String> {
        match (self, other) {
            (
                Type::Pointer {
                    is_const: a,
                    pointee: x,
                },
                Type::Pointer {
                    is_const: b,
                    pointee: y,
                },
            )
            | (
                Type::Reference {
                    is_const: a,
                    pointee: x,
                },
                Type::Reference {
                    is_const: b,
                    pointee: y,
                },
            ) if *a == b => x.merge(*y),
            (Type::Array(n, x), Type::Array(m, y)) if *n == m => x.merge(*y),
            (Type::UnnamedRecord(a), Type::UnnamedRecord(b)) => a.merge(*b),
            (a, b) if *a == b && !a.has_record() => Ok(()),
            (a, b) => Err(format!("the type {a:?} differs from {b:?} between targets")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    Str(String),
    /// A Rust expression.
    Other(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(field: Type, size: usize, target: TargetId) -> Record {
        Record {
            name: "R".to_string(),
            kind: RecordKind::Struct,
            fields: vec![Field {
                name: "x".to_string(),
                kind: FieldKind::Plain(field),
            }],
            bases: Vec::new(),
            virtual_methods: Vec::new(),
            emit_interface_trait: true,
            inner: Namespace::new(),
            layout: Variants::single(
                target,
                Layout {
                    size,
                    align: size,
                    offsets: vec![0],
                },
            ),
        }
    }

    fn namespace_of(record: Record) -> Namespace {
        let mut namespace = Namespace::new();
        namespace.records.push(record);
        namespace
    }

    #[test]
    fn equal_layouts_merge_into_one_group() {
        let mut a = namespace_of(record(Type::Int, 4, 0));
        a.merge(namespace_of(record(Type::Int, 4, 1))).unwrap();
        let groups = a.records[0].layout.groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, vec![0, 1]);
    }

    #[test]
    fn different_layouts_stay_apart_with_their_targets() {
        let mut a = namespace_of(record(Type::Int, 4, 0));
        a.merge(namespace_of(record(Type::Int, 8, 1))).unwrap();
        a.merge(namespace_of(record(Type::Int, 4, 2))).unwrap();
        let groups = a.records[0].layout.groups();
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].0.clone(), groups[0].1.size), (vec![0, 2], 4));
        assert_eq!((groups[1].0.clone(), groups[1].1.size), (vec![1], 8));
    }

    #[test]
    fn a_field_of_another_type_is_an_error() {
        let mut a = namespace_of(record(Type::Int, 4, 0));
        let error = a.merge(namespace_of(record(Type::Long, 4, 1))).unwrap_err();
        assert!(error.contains("R") && error.contains("field x"), "{error}");
    }

    #[test]
    fn an_enum_base_type_may_differ_per_target() {
        let typedef = |type_, target| Typedef {
            name: "E".to_string(),
            type_: Variants::single(target, type_),
            inner: Namespace::new(),
        };
        let mut a = Namespace::new();
        a.typedefs.push(typedef(Type::UInt, 0));
        let mut b = Namespace::new();
        b.typedefs.push(typedef(Type::Int, 1));
        a.merge(b).unwrap();
        assert_eq!(a.typedefs[0].type_.groups().len(), 2);
    }

    #[test]
    fn a_constant_may_differ_per_target() {
        let constant = |value, target| Constant {
            name: "k".to_string(),
            value: Variants::single(target, (Type::Int, Value::Signed(value))),
        };
        let mut a = Namespace::new();
        a.constants.push(constant(-1, 0));
        let mut b = Namespace::new();
        b.constants.push(constant(-2, 1));
        a.merge(b).unwrap();
        assert_eq!(a.constants[0].value.groups().len(), 2);
    }

    #[test]
    fn an_item_missing_on_a_target_is_an_error() {
        let mut a = namespace_of(record(Type::Int, 4, 0));
        let error = a.merge(Namespace::new()).unwrap_err();
        assert!(error.contains("records differ"), "{error}");
    }
}
