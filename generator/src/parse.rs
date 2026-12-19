// Adapted from `com-scrape` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah Johnston,
// MIT OR Apache-2.0; see NOTICE. Changes: bit-field runs, packing, and the layout clang gives each
// record; the options are the VST3 ones, fixed here.

//! Reads the declarations of a translation unit into the model, for one target.

use std::collections::HashSet;
use std::error::Error;

use crate::clang::{self, *};
use crate::model::Type;
use crate::model::*;

/// Types the bindings leave out: they use the C++ library or are not part of the interfaces.
const SKIP_TYPES: [&str; 5] = [
    "Steinberg::SKI::Detail::Adopt",
    "Steinberg::ConstStringTable",
    "Steinberg::FUID",
    "Steinberg::FReleaser",
    "Steinberg::LARGE_INT",
];

/// The alignment of a pointer on every supported (64-bit) target.
const POINTER_ALIGN: usize = 8;

/// Interfaces that get no `...Trait`: `FUnknown`'s methods are `Unknown`'s.
const SKIP_INTERFACE_TRAITS: [&str; 1] = ["Steinberg::FUnknown"];

/// Reads the interface id out of the tokens of `DECLARE_CLASS_IID (Name, l1, l2, l3, l4)`.
fn parse_iid(tokens: &[&str]) -> Result<Option<String>, String> {
    if tokens.first() != Some(&"DECLARE_CLASS_IID") {
        return Ok(None);
    }

    // DECLARE_CLASS_IID ( Name , l1 , l2 , l3 , l4 )
    let shape_ok = tokens.len() == 12
        && tokens[1] == "("
        && tokens[3] == ","
        && tokens[5] == ","
        && tokens[7] == ","
        && tokens[9] == ","
        && tokens[11] == ")";
    if !shape_ok {
        return Err(format!("unexpected tokens in an interface id: {tokens:?}"));
    }

    let mut longs = Vec::new();
    for token in [tokens[4], tokens[6], tokens[8], tokens[10]] {
        let digits = token.trim_end_matches(['u', 'U']);
        let hex = digits
            .strip_prefix("0x")
            .or_else(|| digits.strip_prefix("0X"))
            .ok_or_else(|| format!("interface id part {token} is not a hex literal"))?;
        let value = u32::from_str_radix(hex, 16)
            .map_err(|_| format!("interface id part {token} is not a 32-bit hex literal"))?;
        longs.push(format!("{value:#010X}"));
    }

    Ok(Some(format!(
        "crate::support::uid({}, {}, {}, {})",
        longs[0], longs[1], longs[2], longs[3]
    )))
}

pub fn parse(cursor: &Cursor, target: TargetId) -> Result<Namespace, Box<dyn Error>> {
    let mut parser = Parser {
        target,
        skip_types: SKIP_TYPES.iter().map(|s| s.to_string()).collect(),
        skip_interface_traits: SKIP_INTERFACE_TRAITS
            .iter()
            .map(|s| s.to_string())
            .collect(),
    };
    let mut namespace = Namespace::new();

    cursor.visit_children(|cursor| parser.visit(&mut namespace, cursor))?;

    // Different versions of clang visit definitions in different orders. Sort all definitions so
    // that the output is the same on every machine.
    namespace.sort();

    Ok(namespace)
}

struct Parser {
    target: TargetId,
    skip_types: HashSet<String>,
    skip_interface_traits: HashSet<String>,
}

/// A bit-field read from a record, before the runs are formed.
struct PendingBit {
    field: BitField,
    /// The offset of the bit-field from the start of the record, in bits.
    offset: usize,
}

impl Parser {
    fn single<T: Clone>(&self, value: T) -> Variants<T> {
        Variants::single(self.target, value)
    }

    fn visit(&mut self, namespace: &mut Namespace, cursor: &Cursor) -> Result<(), Box<dyn Error>> {
        if cursor.is_in_system_header() {
            return Ok(());
        }

        match cursor.kind() {
            CursorKind::Namespace => {
                // Skip the contents of unnamed namespaces
                if cursor.is_anonymous() {
                    return Ok(());
                }

                let name = cursor.name();
                let name_str = name.to_str().unwrap();

                if !namespace.children.contains_key(name_str) {
                    namespace
                        .children
                        .insert(name_str.to_string(), Namespace::new());
                }
                let child_namespace = namespace.children.get_mut(name_str).unwrap();
                cursor.visit_children(|cursor| self.visit(child_namespace, cursor))?;
            }
            CursorKind::TypedefDecl | CursorKind::TypeAliasDecl => {
                let typedef = cursor.type_().unwrap();
                let name = typedef.typedef_name().unwrap();
                let name_str = name.to_str().unwrap();

                let canonical_name = self.canonical_name(cursor);
                if self.skip_types.contains(&canonical_name) {
                    return Ok(());
                }

                let type_ =
                    self.parse_type(cursor.typedef_underlying_type().unwrap(), cursor.location())?;

                namespace.typedefs.push(Typedef {
                    name: name_str.to_string(),
                    type_: self.single(type_),
                    inner: Namespace::new(),
                });
            }
            CursorKind::EnumDecl => {
                let name = cursor.name();
                let name_str = name.to_str().unwrap();

                let canonical_name = self.canonical_name(cursor);
                if self.skip_types.contains(&canonical_name) {
                    return Ok(());
                }

                let int_type =
                    self.parse_type(cursor.enum_integer_type().unwrap(), cursor.location())?;

                let constant_type = if cursor.is_anonymous() {
                    int_type.clone()
                } else {
                    self.parse_type(cursor.type_().unwrap(), cursor.location())?
                };

                let canonical_type = cursor.enum_integer_type().unwrap().canonical_type();
                let signed = match canonical_type.kind() {
                    TypeKind::Char_U
                    | TypeKind::UChar
                    | TypeKind::UShort
                    | TypeKind::UInt
                    | TypeKind::ULong
                    | TypeKind::ULongLong => false,
                    TypeKind::Char_S
                    | TypeKind::SChar
                    | TypeKind::Short
                    | TypeKind::Int
                    | TypeKind::Long
                    | TypeKind::LongLong => true,
                    _ => return Err(format!("unhandled enum type {:?}", int_type).into()),
                };

                let mut constants = Vec::new();
                cursor.visit_children(|cursor| -> Result<(), Box<dyn Error>> {
                    if cursor.kind() == CursorKind::EnumConstantDecl {
                        let value = if signed {
                            match u64::try_from(cursor.enum_constant_value().unwrap()) {
                                // The same number as an unsigned enum's: it prints the same.
                                Ok(value) => Value::Unsigned(value),
                                Err(_) => Value::Signed(cursor.enum_constant_value().unwrap()),
                            }
                        } else {
                            Value::Unsigned(cursor.enum_constant_value_unsigned().unwrap())
                        };

                        constants.push(Constant {
                            name: cursor.name().to_str().unwrap().to_string(),
                            value: self.single((constant_type.clone(), value)),
                        });
                    }

                    Ok(())
                })?;

                if cursor.is_anonymous() {
                    namespace.constants.extend(constants);
                } else {
                    let mut inner = Namespace::new();
                    inner.constants.extend(constants);

                    namespace.typedefs.push(Typedef {
                        name: name_str.to_string(),
                        type_: self.single(int_type),
                        inner,
                    });
                }
            }
            CursorKind::VarDecl => {
                let type_ = cursor.type_().unwrap();
                if type_.is_const() {
                    let eval_result = cursor.evaluate();
                    let value = match eval_result.kind() {
                        EvalResultKind::Int => {
                            if eval_result.is_unsigned_int() || eval_result.as_long_long() >= 0 {
                                Some(Value::Unsigned(eval_result.as_unsigned()))
                            } else {
                                Some(Value::Signed(eval_result.as_long_long()))
                            }
                        }
                        EvalResultKind::Float => Some(Value::Float(eval_result.as_double())),
                        EvalResultKind::StrLiteral => Some(Value::Str(
                            eval_result.as_str().unwrap().to_str().unwrap().to_string(),
                        )),
                        EvalResultKind::Other => {
                            let tokens = cursor.tokens();

                            let token_string_refs: Vec<StringRef> = (0..tokens.len())
                                .map(|i| tokens.get(i).unwrap().spelling())
                                .collect();

                            let token_strings: Vec<&str> = token_string_refs
                                .iter()
                                .map(|t| t.to_str().unwrap())
                                .collect();

                            parse_iid(&token_strings)?.map(Value::Other)
                        }
                    };

                    if let Some(value) = value {
                        let type_ = self.parse_type(type_, cursor.location())?;

                        namespace.constants.push(Constant {
                            name: cursor.name().to_str().unwrap().to_string(),
                            value: self.single((type_, value)),
                        });
                    }
                }
            }
            CursorKind::StructDecl | CursorKind::UnionDecl | CursorKind::ClassDecl => {
                let name = cursor.name();
                let name_str = name.to_str().unwrap();

                let canonical_name = self.canonical_name(cursor);
                if self.skip_types.contains(&canonical_name) {
                    return Ok(());
                }

                if cursor.is_definition() {
                    // Skip unnamed records here, as parse_type will take care of them
                    if !cursor.is_anonymous() {
                        let record = self.parse_record(cursor.type_().unwrap())?;
                        namespace.records.push(record);
                    }
                } else if !cursor.has_definition() {
                    namespace.extern_records.push(ExternRecord {
                        name: name_str.to_string(),
                    });
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn parse_record(&mut self, record: clang::Type) -> Result<Record, Box<dyn Error>> {
        let decl = record.declaration();
        let decl = decl.definition().unwrap_or(decl);
        let name = decl.name().to_str().unwrap().to_string();
        let kind = match decl.kind() {
            CursorKind::StructDecl | CursorKind::ClassDecl => RecordKind::Struct,
            CursorKind::UnionDecl => RecordKind::Union,
            _ => unreachable!(),
        };

        let size = record
            .size()
            .ok_or_else(|| format!("record {name} has no size"))?;
        let align = record
            .align()
            .ok_or_else(|| format!("record {name} has no alignment"))?;

        let mut fields: Vec<Field> = Vec::new();
        let mut offsets: Vec<usize> = Vec::new();
        let mut virtual_methods = Vec::new();
        let mut bit_runs = 0;
        let mut anonymous_fields = 0;
        let mut pending_bits: Vec<PendingBit> = Vec::new();
        // The largest alignment the fields would have without `#pragma pack`.
        let mut natural_align = 1;

        decl.visit_children(|cursor| -> Result<(), Box<dyn Error>> {
            let is_field = matches!(cursor.kind(), CursorKind::FieldDecl | CursorKind::UnionDecl);

            if cursor.kind() == CursorKind::FieldDecl && cursor.is_bit_field() {
                let field_name = cursor.name().to_str().unwrap().to_string();
                let type_ = cursor.type_().unwrap();
                require_unsigned_integer(&type_, &name, &field_name)?;
                natural_align = natural_align.max(type_.align().unwrap_or(1));
                let offset = cursor
                    .field_offset_bits()
                    .ok_or_else(|| format!("no offset for bit-field {name}::{field_name}"))?;
                let width = cursor
                    .bit_width()
                    .ok_or_else(|| format!("no width for bit-field {name}::{field_name}"))?;
                let type_ = self.parse_type(type_, cursor.location())?;
                pending_bits.push(PendingBit {
                    field: BitField {
                        name: field_name,
                        type_,
                        offset: 0,
                        width,
                    },
                    offset,
                });
                return Ok(());
            }

            if is_field || cursor.kind() == CursorKind::CxxMethod {
                flush_bit_run(
                    &name,
                    &mut pending_bits,
                    &mut bit_runs,
                    &mut fields,
                    &mut offsets,
                )?;
            }

            match cursor.kind() {
                // Check for UnionDecl to handle anonymous unions
                CursorKind::FieldDecl | CursorKind::UnionDecl => {
                    let clang_type = cursor.type_().unwrap();
                    natural_align = natural_align.max(clang_type.align().unwrap_or(1));

                    let (field_name, offset) = if cursor.is_anonymous() {
                        let n = anonymous_fields;
                        anonymous_fields += 1;
                        // The members of an anonymous union are members of the record, and
                        // clang can find one by name: the union starts where its first does.
                        let member = first_member_name(cursor).ok_or_else(|| {
                            format!("anonymous member of {name} has no named member")
                        })?;
                        let offset = record.offset_of_bits(&member).ok_or_else(|| {
                            format!("no offset for the anonymous member of {name} holding {member}")
                        })?;
                        (format!("__field{n}"), offset)
                    } else {
                        let field_name = cursor.name().to_str().unwrap().to_string();
                        let offset = cursor
                            .field_offset_bits()
                            .ok_or_else(|| format!("no offset for field {name}::{field_name}"))?;
                        (field_name, offset)
                    };
                    if !offset.is_multiple_of(8) {
                        return Err(
                            format!("field {name}::{field_name} is not byte aligned").into()
                        );
                    }

                    let type_ = self.parse_type(clang_type, cursor.location())?;

                    fields.push(Field {
                        name: field_name,
                        kind: FieldKind::Plain(type_),
                    });
                    offsets.push(offset / 8);
                }
                CursorKind::CxxMethod if cursor.is_virtual() => {
                    let mut arguments = Vec::new();

                    for i in 0..cursor.num_arguments().unwrap() {
                        let arg = cursor.argument(i).unwrap();

                        let arg_type = arg.type_().unwrap();

                        // Apply array-to-pointer decay for argument types
                        let canonical_type = arg_type.canonical_type();
                        let type_ = if canonical_type.kind() == TypeKind::ConstantArray {
                            let is_const = canonical_type.is_const();
                            let array_type = self.parse_type(arg_type, arg.location())?;
                            Type::Pointer {
                                is_const,
                                pointee: Box::new(array_type),
                            }
                        } else {
                            self.parse_type(arg_type, arg.location())?
                        };

                        arguments.push(Argument {
                            name: arg.name().to_str().unwrap().to_string(),
                            type_,
                        });
                    }

                    let result_type =
                        self.parse_type(cursor.result_type().unwrap(), cursor.location())?;

                    virtual_methods.push(Method {
                        name: cursor.name().to_str().unwrap().to_string(),
                        arguments,
                        result_type,
                    });
                }
                _ => {}
            }

            Ok(())
        })?;
        flush_bit_run(
            &name,
            &mut pending_bits,
            &mut bit_runs,
            &mut fields,
            &mut offsets,
        )?;

        if !virtual_methods.is_empty() {
            // The vtable pointer.
            natural_align = natural_align.max(POINTER_ALIGN);
        }
        if align < natural_align {
            // Only 32-bit Windows packs the headers' records (`vstpshpack4.h`).
            return Err(format!(
                "record {name} is packed (alignment {align}, its fields {natural_align}): packed records are not supported"
            )
            .into());
        }

        let bases = self.collect_bases(&decl)?;

        let canonical_name = self.canonical_name(&decl);
        let emit_interface_trait = !self.skip_interface_traits.contains(&canonical_name);

        let mut inner = Namespace::new();
        decl.visit_children(|cursor| self.visit(&mut inner, cursor))?;

        Ok(Record {
            name,
            kind,
            fields,
            bases,
            virtual_methods,
            emit_interface_trait,
            inner,
            layout: self.single(Layout {
                size,
                align,
                offsets,
            }),
        })
    }

    fn collect_bases(&self, decl: &Cursor) -> Result<Vec<Base>, Box<dyn Error>> {
        let mut bases = Vec::new();

        decl.visit_children(|cursor| -> Result<(), Box<dyn Error>> {
            if cursor.kind() == CursorKind::CxxBaseSpecifier {
                let decl = cursor.type_().unwrap().declaration();
                let decl = decl.definition().unwrap_or(decl);

                let name = decl.name();
                let transitive_bases = self.collect_bases(&decl)?;

                let canonical_name = self.canonical_name(&decl);
                let emit_interface_trait = !self.skip_interface_traits.contains(&canonical_name);

                bases.push(Base {
                    name: name.to_str().unwrap().to_string(),
                    bases: transitive_bases,
                    emit_interface_trait,
                });
            }

            Ok(())
        })?;

        Ok(bases)
    }

    fn parse_type(
        &mut self,
        type_: clang::Type,
        location: Location,
    ) -> Result<Type, Box<dyn Error>> {
        match type_.kind() {
            TypeKind::Void => Ok(Type::Void),
            TypeKind::Bool => Ok(Type::Bool),
            TypeKind::Char_U | TypeKind::Char_S => Ok(Type::Char),
            TypeKind::UChar => Ok(Type::UChar),
            TypeKind::UShort => Ok(Type::UShort),
            TypeKind::UInt => Ok(Type::UInt),
            TypeKind::SChar => Ok(Type::SChar),
            TypeKind::Char16 => Ok(Type::Unsigned(2)),
            TypeKind::WChar => Ok(Type::Unsigned(type_.size().ok_or("wchar_t has no size")?)),
            TypeKind::ULong => Ok(Type::ULong),
            TypeKind::ULongLong => Ok(Type::ULongLong),
            TypeKind::Short => Ok(Type::Short),
            TypeKind::Int => Ok(Type::Int),
            TypeKind::Long => Ok(Type::Long),
            TypeKind::LongLong => Ok(Type::LongLong),
            TypeKind::Float => Ok(Type::Float),
            TypeKind::Double => Ok(Type::Double),
            TypeKind::Pointer => {
                let pointee = type_.pointee().unwrap();
                Ok(Type::Pointer {
                    is_const: pointee.is_const(),
                    pointee: Box::new(self.parse_type(pointee, location)?),
                })
            }
            TypeKind::LValueReference => {
                let pointee = type_.pointee().unwrap();
                Ok(Type::Reference {
                    is_const: pointee.is_const(),
                    pointee: Box::new(self.parse_type(pointee, location)?),
                })
            }
            TypeKind::Record => {
                let decl = type_.declaration();
                if decl.is_anonymous() {
                    Ok(Type::UnnamedRecord(Box::new(self.parse_record(type_)?)))
                } else {
                    let name = decl.name().to_str().unwrap().to_string();
                    Ok(Type::Record(name))
                }
            }
            TypeKind::Enum => {
                let decl = type_.declaration();
                Ok(Type::Typedef(decl.name().to_str().unwrap().to_string()))
            }
            TypeKind::Typedef => {
                // Handle fixed-width integer types from <cstdint>
                let declaration = type_.declaration();
                if declaration.is_in_system_header() {
                    match type_.typedef_name().unwrap().to_str().unwrap() {
                        "int8_t" => return Ok(Type::Signed(1)),
                        "int16_t" => return Ok(Type::Signed(2)),
                        "int32_t" => return Ok(Type::Signed(4)),
                        "int64_t" => return Ok(Type::Signed(8)),
                        "uint8_t" => return Ok(Type::Unsigned(1)),
                        "uint16_t" => return Ok(Type::Unsigned(2)),
                        "uint32_t" => return Ok(Type::Unsigned(4)),
                        "uint64_t" => return Ok(Type::Unsigned(8)),
                        _ => {}
                    }
                }

                let name = type_.typedef_name().unwrap().to_str().unwrap().to_string();
                Ok(Type::Typedef(name))
            }
            TypeKind::ConstantArray => {
                let size = type_.array_size().unwrap();
                let element_type =
                    self.parse_type(type_.array_element_type().unwrap(), location)?;
                Ok(Type::Array(size, Box::new(element_type)))
            }
            TypeKind::Elaborated => self.parse_type(type_.named_type().unwrap(), location),
            _ => Err(format!(
                "error at {location}: unhandled type kind {:?}",
                type_.kind()
            )
            .into()),
        }
    }

    fn canonical_name(&self, decl: &Cursor) -> String {
        let mut components = Vec::new();

        let mut parent = decl.semantic_parent();
        while let Some(cursor) = parent.take() {
            if cursor.is_translation_unit() {
                break;
            }

            parent = cursor.semantic_parent();
            components.push(cursor);
        }

        let mut result = String::new();
        for cursor in components.into_iter().rev() {
            if !cursor.is_anonymous() {
                result.push_str(cursor.name().to_str().unwrap());
                result.push_str("::");
            }
        }

        result.push_str(decl.name().to_str().unwrap());

        result
    }
}

/// The name of the first named member of an anonymous union or struct.
fn first_member_name(decl: &Cursor) -> Option<String> {
    let mut found = None;
    let _ = decl.visit_children(|cursor| -> Result<(), ()> {
        if found.is_none() && cursor.kind() == CursorKind::FieldDecl && !cursor.is_anonymous() {
            found = Some(cursor.name().to_str().unwrap().to_string());
        }
        Ok(())
    });
    found
}

fn require_unsigned_integer(
    type_: &clang::Type,
    record: &str,
    field: &str,
) -> Result<(), Box<dyn Error>> {
    match type_.canonical_type().kind() {
        TypeKind::UChar | TypeKind::UShort | TypeKind::UInt | TypeKind::ULong | TypeKind::ULongLong => {
            Ok(())
        }
        kind => Err(format!(
            "bit-field {record}::{field} has type {kind:?}: only unsigned integer bit-fields are supported"
        )
        .into()),
    }
}

/// Turns the pending bit-fields into one field of storage bytes, with the bit-fields inside it.
fn flush_bit_run(
    record: &str,
    pending: &mut Vec<PendingBit>,
    runs: &mut usize,
    fields: &mut Vec<Field>,
    offsets: &mut Vec<usize>,
) -> Result<(), Box<dyn Error>> {
    if pending.is_empty() {
        return Ok(());
    }

    let first = &pending[0];
    let start = first.offset;
    if !start.is_multiple_of(8) {
        return Err(format!(
            "bit-field {record}::{} does not start on a byte",
            first.field.name
        )
        .into());
    }
    let end = pending
        .iter()
        .map(|bit| bit.offset + bit.field.width)
        .max()
        .unwrap();
    let bytes = (end - start).div_ceil(8);
    if bytes > 8 {
        return Err(format!(
            "the bit-fields of {record} starting at {} span {bytes} bytes: at most 8 are supported",
            first.field.name
        )
        .into());
    }

    let bit_fields = pending
        .drain(..)
        .map(|bit| BitField {
            offset: bit.offset - start,
            ..bit.field
        })
        .collect();

    fields.push(Field {
        name: format!("__bits{runs}"),
        kind: FieldKind::Bits(BitRun {
            bytes,
            fields: bit_fields,
        }),
    });
    offsets.push(start / 8);
    *runs += 1;

    Ok(())
}
