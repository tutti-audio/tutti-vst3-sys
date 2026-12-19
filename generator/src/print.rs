// Adapted from `com-scrape` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah Johnston,
// MIT OR Apache-2.0; see NOTICE. Changes: per-target `cfg`s for what differs between targets,
// layout assertions, bit-field accessors, and the paths of the support types.

//! Prints the model as Rust.

use std::collections::HashSet;
use std::io::{self, Write};

use crate::model::{
    ExternRecord, FieldKind, Method, Namespace, Record, RecordKind, Type, Value, Variants,
};
use crate::targets::cfg_for;

struct UnnamedRecordScope {
    prefix: String,
    records: Vec<Record>,
}

impl UnnamedRecordScope {
    fn next_name(&self) -> String {
        format!("{}__type{}", self.prefix, self.records.len())
    }

    fn add_record(&mut self, record: Record) {
        self.records.push(record);
    }
}

pub struct RustPrinter<W> {
    sink: W,
    reserved: HashSet<&'static str>,
    indent_level: usize,
    unnamed_records: Vec<UnnamedRecordScope>,
}

/// Words that are Rust keywords and can be written as raw identifiers.
const RESERVED: [&str; 45] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let",
    "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return",
    "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "virtual",
    "where",
];

impl<W: Write> RustPrinter<W> {
    pub fn new(sink: W) -> RustPrinter<W> {
        RustPrinter {
            sink,
            reserved: HashSet::from(RESERVED),
            indent_level: 0,
            unnamed_records: Vec::new(),
        }
    }

    fn indent(&self) -> String {
        "    ".repeat(self.indent_level)
    }

    #[rustfmt::skip]
    pub fn print_namespace(&mut self, namespace: &Namespace) -> io::Result<()> {
        self.push_unnamed_records("");

        let indent = self.indent();

        for typedef in &namespace.typedefs {
            let name = &typedef.name;

            // An enum's underlying type may differ between targets: one alias per group.
            for (targets, type_) in sorted_groups(&typedef.type_) {
                if let Some(cfg) = cfg_for(targets) {
                    writeln!(self.sink, "{indent}#[cfg({cfg})]")?;
                }
                write!(self.sink, "{indent}pub type {name} = ")?;
                self.print_type(type_)?;
                writeln!(self.sink, ";")?;
            }

            if !typedef.inner.is_empty() {
                writeln!(self.sink, "{indent}pub mod {name}_ {{")?;
                writeln!(self.sink, "{indent}    #[allow(unused_imports)]")?;
                writeln!(self.sink, "{indent}    use super::*;")?;

                self.indent_level += 1;
                self.print_namespace(&typedef.inner)?;
                self.indent_level -= 1;

                writeln!(self.sink, "{indent}}}")?;
            }
        }

        for record in &namespace.records {
            self.print_record(record)?;
        }

        for record in &namespace.extern_records {
            self.print_extern_record(record)?;
        }

        for constant in &namespace.constants {
            let name = &constant.name;
            // A constant's value or type may differ between targets: one item per group.
            for (targets, (type_, value)) in sorted_groups(&constant.value) {
                if let Some(cfg) = cfg_for(targets) {
                    writeln!(self.sink, "{indent}#[cfg({cfg})]")?;
                }
                write!(self.sink, "{indent}pub const {name}: ")?;
                self.print_type(type_)?;
                write!(self.sink, " = ")?;
                match value {
                    Value::Signed(value) => write!(self.sink, "{value:?}")?,
                    Value::Unsigned(value) => write!(self.sink, "{value:?}")?,
                    Value::Float(value) => write!(self.sink, "{value:?}")?,
                    Value::Str(value) => write!(
                        self.sink,
                        "b\"{}\\0\".as_ptr() as *const ::core::ffi::c_char",
                        escape_bytes(value)?
                    )?,
                    Value::Other(value) => write!(self.sink, "{value}")?,
                }
                writeln!(self.sink, ";")?;
            }
        }

        for (name, child) in &namespace.children {
            if !child.is_empty() {
                writeln!(self.sink, "{indent}pub mod {name} {{")?;
                writeln!(self.sink, "{indent}    #[allow(unused_imports)]")?;
                writeln!(self.sink, "{indent}    use super::*;")?;

                self.indent_level += 1;
                self.print_namespace(child)?;
                self.indent_level -= 1;

                writeln!(self.sink, "{indent}}}")?;
            }
        }

        self.pop_unnamed_records()?;

        Ok(())
    }

    fn print_extern_record(&mut self, record: &ExternRecord) -> io::Result<()> {
        let indent = self.indent();
        let name = &record.name;
        writeln!(self.sink, "{indent}#[repr(C)]")?;
        writeln!(self.sink, "{indent}#[derive(Copy, Clone)]")?;
        writeln!(self.sink, "{indent}pub struct {name} {{")?;
        writeln!(self.sink, "{indent}    _private: [u8; 0],")?;
        writeln!(self.sink, "{indent}}}")?;
        Ok(())
    }

    #[rustfmt::skip]
    fn print_record(&mut self, record: &Record) -> io::Result<()> {
        self.push_unnamed_records(&record.name);

        let needs_module = !record.inner.is_empty();

        let name = &record.name;

        if needs_module {
            let indent = self.indent();

            writeln!(self.sink, "{indent}mod __{name}_wrapper {{")?;
            writeln!(self.sink, "{indent}    #[allow(unused_imports)]")?;
            writeln!(self.sink, "{indent}    use super::*;")?;
            writeln!(self.sink, "{indent}    #[allow(unused_imports)]")?;
            writeln!(self.sink, "{indent}    use super::{name}_::*;")?;

            self.indent_level += 1;
            self.print_record_body(record)?;
            self.print_interface(record)?;
            self.indent_level -= 1;

            writeln!(self.sink, "{indent}}}")?;
            writeln!(self.sink, "{indent}pub use __{name}_wrapper::*;")?;

            writeln!(self.sink, "{indent}pub mod {name}_ {{")?;
            writeln!(self.sink, "{indent}    #[allow(unused_imports)]")?;
            writeln!(self.sink, "{indent}    use super::*;")?;

            self.indent_level += 1;
            self.print_namespace(&record.inner)?;
            self.indent_level -= 1;

            writeln!(self.sink, "{indent}}}")?;
        } else {
            self.print_record_body(record)?;
            self.print_interface(record)?;
        }

        self.pop_unnamed_records()?;

        Ok(())
    }

    fn print_record_body(&mut self, record: &Record) -> io::Result<()> {
        let indent = self.indent();
        let name = &record.name;
        let record_kind = match record.kind {
            RecordKind::Struct => "struct",
            RecordKind::Union => "union",
        };

        writeln!(self.sink, "{indent}#[repr(C)]")?;
        writeln!(self.sink, "{indent}#[derive(Copy, Clone)]")?;
        writeln!(self.sink, "{indent}pub {record_kind} {name} {{")?;

        if record.is_interface() {
            writeln!(self.sink, "{indent}    pub vtbl: *const {name}Vtbl,")?;
        }

        for field in &record.fields {
            let field_name = self.ident(&field.name);
            write!(self.sink, "{indent}    pub {field_name}: ")?;
            match &field.kind {
                FieldKind::Plain(type_) => self.print_type(type_)?,
                FieldKind::Bits(run) => write!(self.sink, "[u8; {}]", run.bytes)?,
            }
            writeln!(self.sink, ",")?;
        }

        writeln!(self.sink, "{indent}}}")?;

        self.print_bit_accessors(record)?;
        self.print_layout(record)?;

        Ok(())
    }

    /// `const fn` getters and setters for the bit-fields, over the bytes that store them.
    fn print_bit_accessors(&mut self, record: &Record) -> io::Result<()> {
        let runs: Vec<_> = record
            .fields
            .iter()
            .filter_map(|field| match &field.kind {
                FieldKind::Bits(run) => Some((&field.name, run)),
                FieldKind::Plain(_) => None,
            })
            .collect();
        if runs.is_empty() {
            return Ok(());
        }

        let indent = self.indent();
        let name = &record.name;
        writeln!(self.sink, "{indent}impl {name} {{")?;
        for (storage, run) in runs {
            let storage = self.ident(storage);
            let zeros = ", 0".repeat(8 - run.bytes);
            let bytes = (0..run.bytes)
                .map(|i| format!("self.{storage}[{i}]"))
                .collect::<Vec<_>>()
                .join(", ");
            let load = format!("u64::from_le_bytes([{bytes}{zeros}])");

            for bit in &run.fields {
                let field = &bit.name;
                let offset = bit.offset;
                let width = bit.width;
                let mask = if width == 64 {
                    u64::MAX
                } else {
                    (1u64 << width) - 1
                };
                writeln!(
                    self.sink,
                    "{indent}    /// The `{field}` bit-field: {width} bit(s) at bit {offset} of `{storage}`."
                )?;
                writeln!(self.sink, "{indent}    #[inline]")?;
                write!(self.sink, "{indent}    pub const fn {field}(&self) -> ")?;
                self.print_type(&bit.type_)?;
                writeln!(self.sink, " {{")?;
                write!(
                    self.sink,
                    "{indent}        ((({load}) >> {offset}) & {mask:#X}) as "
                )?;
                self.print_type(&bit.type_)?;
                writeln!(self.sink)?;
                writeln!(self.sink, "{indent}    }}")?;

                writeln!(
                    self.sink,
                    "{indent}    /// Sets the `{field}` bit-field; the bits of `value` above its {width} bit(s) are dropped."
                )?;
                writeln!(self.sink, "{indent}    #[inline]")?;
                write!(
                    self.sink,
                    "{indent}    pub const fn set_{field}(&mut self, value: "
                )?;
                self.print_type(&bit.type_)?;
                writeln!(self.sink, ") {{")?;
                writeln!(
                    self.sink,
                    "{indent}        let bits = ({load} & !({mask:#X} << {offset})) | ((value as u64 & {mask:#X}) << {offset});"
                )?;
                writeln!(self.sink, "{indent}        let bytes = bits.to_le_bytes();")?;
                for i in 0..run.bytes {
                    writeln!(
                        self.sink,
                        "{indent}        self.{storage}[{i}] = bytes[{i}];"
                    )?;
                }
                writeln!(self.sink, "{indent}    }}")?;
            }
        }
        writeln!(self.sink, "{indent}}}")?;

        Ok(())
    }

    /// Compile-time checks of the record's size, alignment and field offsets against the layout
    /// clang gave it, for each target the layout differs on.
    fn print_layout(&mut self, record: &Record) -> io::Result<()> {
        let indent = self.indent();
        let name = &record.name;

        for (targets, layout) in sorted_groups(&record.layout) {
            if let Some(cfg) = cfg_for(targets) {
                writeln!(self.sink, "{indent}#[cfg({cfg})]")?;
            }
            writeln!(self.sink, "{indent}const _: () = {{")?;
            writeln!(
                self.sink,
                "{indent}    assert!(::core::mem::size_of::<{name}>() == {});",
                layout.size
            )?;
            writeln!(
                self.sink,
                "{indent}    assert!(::core::mem::align_of::<{name}>() == {});",
                layout.align
            )?;
            for (field, offset) in record.fields.iter().zip(&layout.offsets) {
                let field_name = self.ident(&field.name);
                writeln!(
                    self.sink,
                    "{indent}    assert!(::core::mem::offset_of!({name}, {field_name}) == {offset});"
                )?;
            }
            writeln!(self.sink, "{indent}}};")?;
        }

        Ok(())
    }

    /// `name`, as a raw identifier when it is a Rust keyword.
    fn ident(&self, name: &str) -> String {
        if self.reserved.contains(name) {
            format!("r#{name}")
        } else {
            name.to_string()
        }
    }

    #[rustfmt::skip]
    fn print_interface(&mut self, record: &Record) -> io::Result<()> {
        if record.is_interface() {
            let indent = self.indent();
            let name = &record.name;

            if record.bases.len() > 1 {
                return Err(io::Error::other(format!("type {name} has more than one base class"),
                ));
            }

            {
                let mut bases = &record.bases;
                while let Some(base) = bases.first() {
                    let base_name = &base.name;
                    writeln!(self.sink, "{indent}// SAFETY: `{name}` derives from `{base_name}` in C++: the layout of `{base_name}Vtbl` is a prefix of `{name}Vtbl`.")?;
                    writeln!(self.sink, "{indent}unsafe impl crate::com::Inherits<{base_name}> for {name} {{}}")?;
                    bases = &base.bases;
                }
            }

            let iid_string = format!("crate::support::tuid_as_guid({name}_iid)");
            let query_interface_fn = "crate::support::FUnknown_query_interface";
            let add_ref_fn = "crate::support::FUnknown_add_ref";
            let release_fn = "crate::support::FUnknown_release";

            writeln!(self.sink, "{indent}impl crate::com::Unknown for {name} {{")?;
            writeln!(self.sink, "{indent}    #[inline]")?;
            writeln!(self.sink, "{indent}    unsafe fn query_interface(this: *mut Self, iid: &crate::com::Guid) -> Option<*mut ::core::ffi::c_void> {{")?;
            writeln!(self.sink, "{indent}        {query_interface_fn}(this as *mut ::core::ffi::c_void, iid)")?;
            writeln!(self.sink, "{indent}    }}")?;
            writeln!(self.sink, "{indent}    #[inline]")?;
            writeln!(self.sink, "{indent}    unsafe fn add_ref(this: *mut Self) -> usize {{")?;
            writeln!(self.sink, "{indent}        {add_ref_fn}(this as *mut ::core::ffi::c_void)")?;
            writeln!(self.sink, "{indent}    }}")?;
            writeln!(self.sink, "{indent}    #[inline]")?;
            writeln!(self.sink, "{indent}    unsafe fn release(this: *mut Self) -> usize {{")?;
            writeln!(self.sink, "{indent}        {release_fn}(this as *mut ::core::ffi::c_void)")?;
            writeln!(self.sink, "{indent}    }}")?;
            writeln!(self.sink, "{indent}}}")?;

            writeln!(self.sink, "{indent}// SAFETY: `{name}` is one pointer to `{name}Vtbl`, and `inherits` follows the C++ base classes.")?;
            writeln!(self.sink, "{indent}unsafe impl crate::com::Interface for {name} {{")?;
            writeln!(self.sink, "{indent}    type Vtbl = {name}Vtbl;")?;
            writeln!(self.sink, "{indent}    const IID: crate::com::Guid = {iid_string};")?;
            writeln!(self.sink, "{indent}    #[inline]")?;
            writeln!(self.sink, "{indent}    fn inherits(iid: &crate::com::Guid) -> bool {{")?;
            write!(self.sink, "{indent}        iid == &Self::IID")?;
            if let Some(base) = record.bases.first() {
                let base_name = &base.name;
                write!(self.sink, " || {base_name}::inherits(iid)")?;
            }
            writeln!(self.sink)?;
            writeln!(self.sink, "{indent}    }}")?;
            writeln!(self.sink, "{indent}}}")?;

            writeln!(self.sink, "{indent}#[repr(C)]")?;
            writeln!(self.sink, "{indent}#[derive(Copy, Clone)]")?;
            writeln!(self.sink, "{indent}pub struct {name}Vtbl {{")?;

            if let Some(base) = record.bases.first() {
                let base_name = &base.name;
                writeln!(self.sink, "{indent}    pub base: {base_name}Vtbl,")?;
            }

            for method in &record.virtual_methods {
                let method_name = &method.name;
                writeln!(
                    self.sink,
                    "{indent}    pub {method_name}: unsafe extern \"system\" fn("
                )?;

                writeln!(self.sink, "{indent}        this: *mut {name},")?;

                self.indent_level += 2;
                self.print_args(method)?;
                self.indent_level -= 2;

                write!(self.sink, "{indent}    )")?;
                if let Type::Void = method.result_type {
                } else {
                    write!(self.sink, " -> ")?;
                    self.print_type(&method.result_type)?;
                }
                writeln!(self.sink, ",")?;
            }

            writeln!(self.sink, "{indent}}}")?;

            // The vtable is the base's vtable, then one pointer per own method in declaration
            // order, as the C++ ABIs lay it out.
            let start = match record.bases.first() {
                Some(base) => format!("::core::mem::size_of::<{}Vtbl>()", base.name),
                None => "0".to_string(),
            };
            writeln!(self.sink, "{indent}const _: () = {{")?;
            writeln!(
                self.sink,
                "{indent}    assert!(::core::mem::size_of::<{name}Vtbl>() == {start} + {} * ::core::mem::size_of::<usize>());",
                record.virtual_methods.len()
            )?;
            for (i, method) in record.virtual_methods.iter().enumerate() {
                writeln!(
                    self.sink,
                    "{indent}    assert!(::core::mem::offset_of!({name}Vtbl, {}) == {start} + {i} * ::core::mem::size_of::<usize>());",
                    method.name,
                )?;
            }
            writeln!(self.sink, "{indent}}};")?;

            if record.emit_interface_trait {
                write!(self.sink, "{indent}pub trait {name}Trait")?;
                {
                    let mut bases = &record.bases;
                    while let Some(base) = bases.first() {
                        if base.emit_interface_trait {
                            let base_name = &base.name;
                            write!(self.sink, ": {base_name}Trait")?;
                            break;
                        }
                        bases = &base.bases;
                    }
                }
                writeln!(self.sink, " {{")?;

                for method in &record.virtual_methods {
                    let method_name = &method.name;

                    writeln!(self.sink, "{indent}    unsafe fn {method_name}(")?;
                    writeln!(self.sink, "{indent}        &self,")?;

                    self.indent_level += 2;
                    self.print_args(method)?;
                    self.indent_level -= 2;

                    write!(self.sink, "{indent}    )")?;
                    if let Type::Void = method.result_type {
                    } else {
                        write!(self.sink, " -> ")?;
                        self.print_type(&method.result_type)?;
                    }
                    writeln!(self.sink, ";")?;
                }

                writeln!(self.sink, "{indent}}}")?;

                writeln!(self.sink, "{indent}impl<P> {name}Trait for P")?;
                writeln!(self.sink, "{indent}where")?;
                writeln!(self.sink, "{indent}    P: crate::com::SmartPtr,")?;
                writeln!(self.sink, "{indent}    P::Target: crate::com::Inherits<{name}>,")?;
                {
                    let mut bases = &record.bases;
                    while let Some(base) = bases.first() {
                        if base.emit_interface_trait {
                            let base_name = &base.name;
                            writeln!(self.sink, "{indent}    P::Target: crate::com::Inherits<{base_name}>,")?;
                        }
                        bases = &base.bases;
                    }
                }
                writeln!(self.sink, "{indent}{{")?;

                for method in &record.virtual_methods {
                    let method_name = &method.name;

                    writeln!(self.sink, "{indent}    #[inline]")?;
                    writeln!(self.sink, "{indent}    unsafe fn {method_name}(")?;
                    writeln!(self.sink, "{indent}        &self,")?;

                    self.indent_level += 2;
                    self.print_args(method)?;
                    self.indent_level -= 2;

                    write!(self.sink, "{indent}    )")?;
                    if let Type::Void = method.result_type {
                    } else {
                        write!(self.sink, " -> ")?;
                        self.print_type(&method.result_type)?;
                    }
                    writeln!(self.sink, " {{")?;
                    writeln!(self.sink, "{indent}        let ptr = self.ptr() as *mut {name};")?;
                    writeln!(self.sink, "{indent}        ((*(*ptr).vtbl).{method_name})(")?;
                    writeln!(self.sink, "{indent}            ptr,")?;

                    self.indent_level += 3;
                    self.print_arg_names(method)?;
                    self.indent_level -= 3;

                    writeln!(self.sink, "{indent}        )")?;
                    writeln!(self.sink, "{indent}    }}")?;
                }

                writeln!(self.sink, "{indent}}}")?;

                writeln!(self.sink, "{indent}impl {name} {{")?;
                writeln!(self.sink, "{indent}    const fn make_vtbl<C, W, const OFFSET: isize>() -> {name}Vtbl")?;
                writeln!(self.sink, "{indent}    where")?;
                writeln!(self.sink, "{indent}        C: {name}Trait + crate::com::Class,")?;
                writeln!(self.sink, "{indent}        W: crate::com::Wrapper<C>,")?;
                writeln!(self.sink, "{indent}    {{")?;

                #[rustfmt::skip]
                for method in &record.virtual_methods {
                    let method_name = &method.name;

                    writeln!(self.sink, "{indent}        unsafe extern \"system\" fn {method_name}<C, W, const OFFSET: isize>(")?;
                    writeln!(self.sink, "{indent}            this: *mut {name},")?;

                    self.indent_level += 3;
                    self.print_args(method)?;
                    self.indent_level -= 3;

                    write!(self.sink, "{indent}        )")?;
                    if let Type::Void = method.result_type {
                    } else {
                        write!(self.sink, " -> ")?;
                        self.print_type(&method.result_type)?;
                    }
                    writeln!(self.sink)?;
                    writeln!(self.sink, "{indent}        where")?;
                    writeln!(self.sink, "{indent}            C: {name}Trait + crate::com::Class,")?;
                    writeln!(self.sink, "{indent}            W: crate::com::Wrapper<C>,")?;
                    writeln!(self.sink, "{indent}        {{")?;
                    writeln!(self.sink, "{indent}            let header_ptr = (this as *mut u8).offset(-OFFSET) as *mut crate::com::Header<C>;")?;
                    writeln!(self.sink, "{indent}            let ptr = <W as crate::com::Wrapper<C>>::data_from_header(header_ptr);")?;
                    writeln!(self.sink, "{indent}            (*ptr).{method_name}(")?;

                    self.indent_level += 4;
                    self.print_arg_names(method)?;
                    self.indent_level -= 4;

                    writeln!(self.sink, "{indent}            )")?;
                    writeln!(self.sink, "{indent}        }}")?;
                };

                writeln!(self.sink, "{indent}        {name}Vtbl {{")?;
                if let Some(base) = record.bases.first() {
                    let base_name = &base.name;
                    writeln!(self.sink, "{indent}            base: {base_name}::make_vtbl::<C, W, OFFSET>(),")?;
                }

                for method in &record.virtual_methods {
                    let method_name = &method.name;
                    writeln!(
                        self.sink,
                        "{indent}            {method_name}: {method_name}::<C, W, OFFSET>,"
                    )?;
                }

                writeln!(self.sink, "{indent}        }}")?;

                writeln!(self.sink, "{indent}    }}")?;
                writeln!(self.sink, "{indent}}}")?;

                writeln!(self.sink, "{indent}// SAFETY: `OBJ` points at a static `{name}Vtbl` that holds a function for each virtual method.")?;
                writeln!(self.sink, "{indent}unsafe impl<C, W, const OFFSET: isize> crate::com::Construct<C, W, OFFSET> for {name}")?;
                writeln!(self.sink, "{indent}where")?;
                writeln!(
                    self.sink,
                    "{indent}    C: {name}Trait + crate::com::Class,"
                )?;
                writeln!(self.sink, "{indent}    W: crate::com::Wrapper<C>,")?;
                writeln!(self.sink, "{indent}{{")?;
                writeln!(self.sink, "{indent}    const OBJ: Self = {name} {{")?;
                writeln!(
                    self.sink,
                    "{indent}        vtbl: &Self::make_vtbl::<C, W, OFFSET>(),"
                )?;
                writeln!(self.sink, "{indent}    }};")?;
                writeln!(self.sink, "{indent}}}")?;
            }
        }

        Ok(())
    }

    fn print_args(&mut self, method: &Method) -> io::Result<()> {
        let mut unnamed_counter = 0;

        let indent = self.indent();

        for arg in &method.arguments {
            let arg_name = &arg.name;
            refuse_shadowing(&method.name, arg_name)?;
            if arg.name.is_empty() {
                write!(self.sink, "{indent}_{unnamed_counter}: ")?;
                unnamed_counter += 1;
            } else if self.reserved.contains(&*arg.name) {
                write!(self.sink, "{indent}r#{arg_name}: ")?;
            } else {
                write!(self.sink, "{indent}{arg_name}: ")?;
            }
            self.print_type(&arg.type_)?;
            writeln!(self.sink, ",")?;
        }

        Ok(())
    }

    fn print_arg_names(&mut self, method: &Method) -> io::Result<()> {
        let mut unnamed_counter = 0;

        let indent = self.indent();

        for arg in &method.arguments {
            let arg_name = &arg.name;
            if arg.name.is_empty() {
                writeln!(self.sink, "{indent}_{unnamed_counter},")?;
                unnamed_counter += 1;
            } else if self.reserved.contains(&*arg.name) {
                writeln!(self.sink, "{indent}r#{arg_name},")?;
            } else {
                writeln!(self.sink, "{indent}{arg_name},")?;
            }
        }

        Ok(())
    }

    fn print_type(&mut self, type_: &Type) -> io::Result<()> {
        match type_ {
            Type::Void => write!(self.sink, "::core::ffi::c_void")?,
            Type::Bool => write!(self.sink, "bool")?,
            Type::Char => write!(self.sink, "::core::ffi::c_char")?,
            Type::UChar => write!(self.sink, "::core::ffi::c_uchar")?,
            Type::UShort => write!(self.sink, "::core::ffi::c_ushort")?,
            Type::UInt => write!(self.sink, "::core::ffi::c_uint")?,
            Type::ULong => write!(self.sink, "::core::ffi::c_ulong")?,
            Type::ULongLong => write!(self.sink, "::core::ffi::c_ulonglong")?,
            Type::SChar => write!(self.sink, "::core::ffi::c_schar")?,
            Type::Short => write!(self.sink, "::core::ffi::c_short")?,
            Type::Int => write!(self.sink, "::core::ffi::c_int")?,
            Type::Long => write!(self.sink, "::core::ffi::c_long")?,
            Type::LongLong => write!(self.sink, "::core::ffi::c_longlong")?,
            Type::Unsigned(size) => match size {
                1 => write!(self.sink, "u8")?,
                2 => write!(self.sink, "u16")?,
                4 => write!(self.sink, "u32")?,
                8 => write!(self.sink, "u64")?,
                _ => {
                    return Err(io::Error::other(format!(
                        "unexpected size {size} for unsigned integer"
                    )));
                }
            },
            Type::Signed(size) => match size {
                1 => write!(self.sink, "i8")?,
                2 => write!(self.sink, "i16")?,
                4 => write!(self.sink, "i32")?,
                8 => write!(self.sink, "i64")?,
                _ => {
                    return Err(io::Error::other(format!(
                        "unexpected size {size} for signed integer"
                    )));
                }
            },
            Type::Float => write!(self.sink, "f32")?,
            Type::Double => write!(self.sink, "f64")?,
            Type::Pointer { is_const, pointee } | Type::Reference { is_const, pointee } => {
                if *is_const {
                    write!(self.sink, "*const ")?;
                } else {
                    write!(self.sink, "*mut ")?;
                }
                self.print_type(pointee)?;
            }
            Type::Record(name) => write!(self.sink, "{name}")?,
            Type::UnnamedRecord(record) => {
                let scope = self.unnamed_record_scope_mut();
                let name = scope.next_name();
                let mut record = (**record).clone();
                record.name = name.clone();
                scope.add_record(record);

                write!(self.sink, "{name}")?;
            }
            Type::Typedef(name) => write!(self.sink, "{name}")?,
            Type::Array(size, elem) => {
                write!(self.sink, "[")?;
                self.print_type(elem)?;
                write!(self.sink, "; {size}]")?
            }
        }

        Ok(())
    }

    fn push_unnamed_records(&mut self, prefix: &str) {
        self.unnamed_records.push(UnnamedRecordScope {
            prefix: prefix.to_string(),
            records: Vec::new(),
        });
    }

    fn unnamed_record_scope_mut(&mut self) -> &mut UnnamedRecordScope {
        self.unnamed_records.last_mut().unwrap()
    }

    fn pop_unnamed_records(&mut self) -> io::Result<()> {
        let unnamed_records = self.unnamed_records.pop().unwrap();

        for record in unnamed_records.records {
            self.print_record(&record)?;
        }

        Ok(())
    }
}

/// The groups of a per-target value, ordered by their first target.
fn sorted_groups<T: Clone>(variants: &Variants<T>) -> Vec<(&[usize], &T)> {
    let mut groups: Vec<(&[usize], &T)> = variants
        .groups()
        .iter()
        .map(|(targets, value)| (targets.as_slice(), value))
        .collect();
    groups.sort_by_key(|(targets, _)| targets.iter().min().copied());
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Field, Layout};

    fn print(record: Record) -> String {
        let mut namespace = Namespace::new();
        namespace.records.push(record);
        let mut out = Vec::new();
        RustPrinter::new(&mut out)
            .print_namespace(&namespace)
            .unwrap();
        String::from_utf8(out).unwrap()
    }

    fn pair(size: usize) -> Layout {
        Layout {
            size,
            align: 4,
            offsets: vec![0],
        }
    }

    fn record(layout: Variants<Layout>) -> Record {
        Record {
            name: "R".to_string(),
            kind: RecordKind::Struct,
            fields: vec![Field {
                name: "type".to_string(),
                kind: FieldKind::Plain(Type::Int),
            }],
            bases: Vec::new(),
            virtual_methods: Vec::new(),
            emit_interface_trait: true,
            inner: Namespace::new(),
            layout,
        }
    }

    #[test]
    fn a_layout_every_target_shares_is_asserted_without_a_cfg() {
        let mut merged = Namespace::new();
        merged.records.push(record(Variants::single(0, pair(4))));
        for target in 1..crate::targets::TARGETS.len() {
            let mut next = Namespace::new();
            next.records.push(record(Variants::single(target, pair(4))));
            merged.merge(next).unwrap();
        }
        let out = print(merged.records.remove(0));
        assert!(!out.contains("#[cfg("), "{out}");
        assert!(
            out.contains("assert!(::core::mem::size_of::<R>() == 4);"),
            "{out}"
        );
        assert!(
            out.contains("assert!(::core::mem::align_of::<R>() == 4);"),
            "{out}"
        );
        // A keyword is a raw identifier, in the field and in its offset.
        assert!(out.contains("pub r#type: ::core::ffi::c_int,"), "{out}");
        assert!(out.contains("offset_of!(R, r#type) == 0"), "{out}");
    }

    #[test]
    fn layouts_that_differ_are_asserted_under_the_targets_that_have_them() {
        // Windows (targets 4 and 5) lays the record out at 8 bytes, the others at 4.
        let mut merged = Namespace::new();
        merged.records.push(record(Variants::single(4, pair(8))));
        for (target, size) in [(5, 8), (0, 4), (1, 4), (2, 4), (3, 4)] {
            let mut next = Namespace::new();
            next.records
                .push(record(Variants::single(target, pair(size))));
            merged.merge(next).unwrap();
        }
        assert_eq!(merged.records[0].layout.groups().len(), 2);

        let out = print(merged.records.remove(0));
        assert!(out.contains("#[cfg(target_os = \"windows\")]"), "{out}");
        assert!(
            out.contains("#[cfg(not(target_os = \"windows\"))]"),
            "{out}"
        );
        assert!(out.contains("size_of::<R>() == 8"), "{out}");
        assert!(out.contains("size_of::<R>() == 4"), "{out}");
    }
}

/// The text of a Rust byte string literal for `text`. Only printable ASCII and the escapes of
/// `\n`, `\r` and `\t` occur in the headers; anything else is refused.
/// Names the shims bind in their bodies: a parameter of the same name would shadow them.
const SHIM_NAMES: [&str; 4] = ["this", "ptr", "header_ptr", "OFFSET"];

/// A parameter named like a local of the generated shims is refused, as it would change what the
/// shim calls.
fn refuse_shadowing(method: &str, argument: &str) -> io::Result<()> {
    if SHIM_NAMES.contains(&argument) {
        return Err(io::Error::other(format!(
            "the method {method} has a parameter named {argument}, which the generated shims use \
             for their own locals: rename it in the printer"
        )));
    }
    Ok(())
}

fn escape_bytes(text: &str) -> io::Result<String> {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            ' '..='~' => out.push(c),
            _ => {
                return Err(io::Error::other(format!(
                    "the string {text:?} has a character the printer does not escape"
                )));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod shadow_tests {
    use super::*;

    #[test]
    fn a_parameter_named_like_a_shim_local_is_refused() {
        for name in SHIM_NAMES {
            let error = refuse_shadowing("m", name).unwrap_err().to_string();
            assert!(
                error.contains(name) && error.contains("method m"),
                "{error}"
            );
        }
        assert!(refuse_shadowing("m", "pointer").is_ok());
    }

    #[test]
    fn a_string_is_escaped_as_a_byte_string() {
        assert_eq!(escape_bytes("a\r\n\"\\").unwrap(), "a\\r\\n\\\"\\\\");
        assert!(escape_bytes("é").is_err());
    }
}
