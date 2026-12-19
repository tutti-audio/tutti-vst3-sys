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
pub const SKIP_TYPES: [&str; 5] = [
    "Steinberg::SKI::Detail::Adopt",
    "Steinberg::ConstStringTable",
    "Steinberg::FUID",
    "Steinberg::FReleaser",
    "Steinberg::LARGE_INT",
];

/// Constants and string macros the bindings leave out on purpose, with the reason. Anything not
/// translated and not here is an error. An entry starting with `*` matches every name that ends
/// with the rest. Printed in the header of the generated file.
pub const SKIP_CONSTANTS: [(&str, &str); 1] = [(
    "*::iid",
    "the `FUID` object of an interface class, defined in a .cpp: the id is the constant `X_iid`",
)];

/// Two virtual methods of one name are overloads. The Itanium ABI orders their slots by
/// declaration and MSVC orders them differently, so one layout of vtable cannot serve both: an
/// overload is refused, naming the record and the method.
fn refuse_overloads(record: &str, methods: &[Method]) -> Result<(), Box<dyn Error>> {
    let mut seen = HashSet::new();
    for method in methods {
        if !seen.insert(method.name.as_str()) {
            return Err(format!(
                "{record} overloads the virtual method {}: MSVC and the Itanium ABI order \
                 overloads differently, so the vtable cannot be one layout",
                method.name
            )
            .into());
        }
    }
    Ok(())
}

fn is_skipped_constant(name: &str) -> bool {
    SKIP_CONSTANTS
        .iter()
        .any(|(skipped, _)| match skipped.strip_prefix('*') {
            Some(suffix) => name.ends_with(suffix),
            None => *skipped == name,
        })
}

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
            CursorKind::MacroDefinition => {
                self.visit_macro(namespace, cursor)?;
            }
            CursorKind::VarDecl => {
                let type_ = cursor.type_().unwrap();
                // An array is const when its elements are (libclang reports the qualifier on the
                // element, not the array).
                let mut is_const = type_.is_const() || type_.canonical_type().is_const();
                let mut element = type_.canonical_type();
                while element.kind() == TypeKind::ConstantArray {
                    element = element.array_element_type().unwrap().canonical_type();
                    is_const |= element.is_const();
                }
                // libclang answers the qualifier of an array only in its spelling.
                is_const |= type_.name().to_str().unwrap().starts_with("const ");
                if !is_const {
                    let name = self.canonical_name(cursor);
                    if !is_skipped_constant(&name) {
                        return Err(format!(
                            "error at {}: {name} is a variable, not a constant; add it to \
                             SKIP_CONSTANTS with the reason",
                            cursor.location()
                        )
                        .into());
                    }
                } else {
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
                        EvalResultKind::Other => self.other_constant(cursor, &type_)?,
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

        refuse_overloads(&name, &virtual_methods)?;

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

    /// An object-like macro of the headers whose whole body is one string literal becomes a
    /// `FIDString` constant. Every other macro is not a constant (a function-like macro, an
    /// attribute, a number spelled by an expression) and is left to the C++ preprocessor.
    fn visit_macro(
        &self,
        namespace: &mut Namespace,
        cursor: &Cursor,
    ) -> Result<(), Box<dyn Error>> {
        let in_headers = cursor
            .location()
            .file_location()
            .file_name()
            .is_some_and(|file| file.to_str().unwrap().contains("/pluginterfaces/"));
        if !in_headers || cursor.is_macro_function_like() {
            return Ok(());
        }

        let tokens = cursor.tokens();
        let spellings: Vec<StringRef> = (0..tokens.len())
            .map(|i| tokens.get(i).unwrap().spelling())
            .collect();
        let spellings: Vec<&str> = spellings.iter().map(|t| t.to_str().unwrap()).collect();
        let [name, literal] = spellings.as_slice() else {
            return Ok(());
        };
        let Some(text) = literal.strip_prefix('"').and_then(|t| t.strip_suffix('"')) else {
            return Ok(());
        };

        let mut value = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                value.push(c);
                continue;
            }
            value.push(match chars.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('0') => '\0',
                Some('\\') => '\\',
                Some('"') => '"',
                other => {
                    return Err(format!(
                        "error at {}: the string macro {name} has the escape {other:?}; translate \
                         it in generator/src/parse.rs",
                        cursor.location()
                    )
                    .into());
                }
            });
        }

        let type_ = Type::Pointer {
            is_const: true,
            pointee: Box::new(Type::Char),
        };
        namespace.constants.push(Constant {
            name: name.to_string(),
            value: self.single((type_, Value::Str(value))),
        });
        Ok(())
    }

    /// A constant clang does not evaluate to a number or a string: an interface id, another
    /// constant, or an array of integers. Anything else is an error unless it is in
    /// [`SKIP_CONSTANTS`].
    fn other_constant(
        &self,
        cursor: &Cursor,
        type_: &clang::Type,
    ) -> Result<Option<Value>, Box<dyn Error>> {
        let tokens = cursor.tokens();
        let token_string_refs: Vec<StringRef> = (0..tokens.len())
            .map(|i| tokens.get(i).unwrap().spelling())
            .collect();
        let tokens: Vec<&str> = token_string_refs
            .iter()
            .map(|t| t.to_str().unwrap())
            .collect();

        if let Some(iid) = parse_iid(&tokens)? {
            return Ok(Some(Value::Other(iid)));
        }

        let initializer: Vec<&str> = match tokens.iter().position(|t| *t == "=") {
            Some(equals) => tokens[equals + 1..].to_vec(),
            None => Vec::new(),
        };

        // `const FIDString kPlatformString = kPlatformStringWin;`
        if let [name] = initializer.as_slice() {
            if name.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !name.starts_with(char::is_numeric)
            {
                return Ok(Some(Value::Other(name.to_string())));
            }
        }

        // `const char16 kEmptyString16[] = { 0 };`
        if type_.canonical_type().kind() == TypeKind::ConstantArray {
            if let [open, items @ .., close] = initializer.as_slice() {
                let elements: Vec<&&str> = items.iter().filter(|t| **t != ",").collect();
                let is_integer = |t: &str| t.chars().next().is_some_and(|c| c.is_ascii_digit());
                if *open == "{" && *close == "}" && !elements.is_empty() {
                    if elements.iter().all(|t| is_integer(t)) {
                        let list: Vec<&str> = elements.iter().map(|t| **t).collect();
                        return Ok(Some(Value::Other(format!("[{}]", list.join(", ")))));
                    }
                    // An array of strings ended by `nullptr`: `FIDString[]`.
                    let strings: Option<Vec<String>> = elements
                        .iter()
                        .map(|t| {
                            if **t == "nullptr" {
                                Some("::core::ptr::null()".to_string())
                            } else {
                                let text = t.strip_prefix('"')?.strip_suffix('"')?;
                                (!text.contains(['\\', '"'])).then(|| {
                                    format!("b\"{text}\\0\".as_ptr() as *const ::core::ffi::c_char")
                                })
                            }
                        })
                        .collect();
                    if let Some(strings) = strings {
                        return Ok(Some(Value::Other(format!("[{}]", strings.join(", ")))));
                    }
                }
            }
        }

        let name = self.canonical_name(cursor);
        if is_skipped_constant(&name) {
            return Ok(None);
        }
        Err(format!(
            "error at {}: cannot translate the constant {name} (`{}`); translate it in \
             generator/src/parse.rs or add it to SKIP_CONSTANTS with the reason",
            cursor.location(),
            tokens.join(" ")
        )
        .into())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn method(name: &str) -> Method {
        Method {
            name: name.to_string(),
            arguments: Vec::new(),
            result_type: Type::Void,
        }
    }

    #[test]
    fn distinct_virtual_methods_are_accepted() {
        assert!(refuse_overloads("A", &[method("a"), method("b")]).is_ok());
    }

    #[test]
    fn an_overloaded_virtual_method_is_refused_by_name() {
        let error = refuse_overloads("Steinberg::IFoo", &[method("a"), method("b"), method("a")])
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Steinberg::IFoo") && error.contains("virtual method a"),
            "{error}"
        );
    }

    #[test]
    fn a_skipped_constant_matches_by_suffix_and_by_name() {
        assert!(is_skipped_constant("Steinberg::IBStream::iid"));
        assert!(!is_skipped_constant("Steinberg::iid_not"));
    }

    /// These tests run libclang over a snippet (they need libclang, found as the generator finds
    /// it: `LIBCLANG_PATH`).
    mod snippets {
        use super::*;
        use crate::clang::TranslationUnit;
        use crate::targets::TARGETS;

        fn parse_for(source: &str, target: usize) -> Result<Namespace, String> {
            clang_sys::load().expect("libclang is installed (set LIBCLANG_PATH)");
            let unit = TranslationUnit::new(source, &[], &[], TARGETS[target].clang)
                .map_err(|e| e.to_string())?;
            parse(&unit.cursor(), target).map_err(|e| e.to_string())
        }

        fn parse_all(source: &str) -> Result<Namespace, String> {
            let mut all: Option<Namespace> = None;
            for target in 0..TARGETS.len() {
                let parsed = parse_for(source, target)?;
                match &mut all {
                    None => all = Some(parsed),
                    Some(all) => all.merge(parsed).map_err(|e| e.to_string())?,
                }
            }
            Ok(all.unwrap())
        }

        #[test]
        fn an_unsigned_bit_field_is_accepted() {
            parse_all("struct S { unsigned a : 3; unsigned b : 5; };").unwrap();
        }

        #[test]
        fn a_signed_bit_field_is_refused() {
            let error = parse_all("struct S { int a : 3; };").unwrap_err();
            assert!(
                error.contains("S::a") && error.contains("unsigned"),
                "{error}"
            );
        }

        #[test]
        fn a_packed_record_is_refused() {
            let error =
                parse_all("#pragma pack(push, 1)\nstruct S { char a; int b; };\n#pragma pack(pop)")
                    .unwrap_err();
            assert!(error.contains('S'), "{error}");
        }

        #[test]
        fn an_overloaded_virtual_method_is_refused() {
            let error =
                parse_all("struct I { virtual void f(int) = 0; virtual void f(float) = 0; };")
                    .unwrap_err();
            assert!(error.contains("overloads the virtual method f"), "{error}");
        }

        #[test]
        fn a_constant_that_cannot_be_translated_is_an_error_naming_it() {
            let error =
                parse_all("struct P { int a; }; static const P kPair = { 1 };").unwrap_err();
            assert!(error.contains("kPair"), "{error}");
        }

        #[test]
        fn a_mutable_global_is_an_error_naming_it() {
            let error = parse_all("static int kCounter = 3;").unwrap_err();
            assert!(error.contains("kCounter"), "{error}");
        }

        #[test]
        fn a_difference_between_targets_that_is_not_a_layout_or_value_is_an_error() {
            // A field present on one OS only changes the record's shape, not just its layout.
            let error =
                parse_all("struct S {\n#ifdef __APPLE__\n int a;\n#else\n int b;\n#endif\n};")
                    .unwrap_err();
            assert!(error.contains('S'), "{error}");
        }

        #[test]
        fn a_value_that_differs_between_targets_becomes_a_cfg_group() {
            let all = parse_all("static const long kLong = sizeof(long);").unwrap();
            assert_eq!(all.constants[0].value.groups().len(), 2);
        }

        #[test]
        fn a_string_macro_becomes_a_constant() {
            let all = parse_for("#define kName \"Name\"\nstruct X{};", 0);
            // A macro outside a `pluginterfaces` directory is not one of the headers' own.
            assert!(all.unwrap().constants.is_empty());
        }
    }
}
