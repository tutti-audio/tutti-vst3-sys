//! Raw, `unsafe` Rust bindings to the VST® 3 interfaces (SDK 3.8.0), generated from Steinberg's
//! `pluginterfaces` headers.
//!
//! These bindings are the C ABI and nothing else: no attempt is made to make the VST 3 API safe.
//! The safe host binding built on them is `tutti-vst3` in
//! [tutti-plugin-formats](https://github.com/tutti-audio/tutti-plugin-formats).
//!
//! # The bindings
//!
//! The bindings are in the [`Steinberg`] module, whose submodules mirror the namespaces of the
//! headers (`Steinberg::Vst`, ...). They hold the interfaces, structs, type aliases, constants and
//! enums. Where a header nests a definition inside a type `SomeType`, it is in the module
//! `SomeType_` (the constants of `enum SomeType`, say).
//!
//! For each interface `IInterface` there are the type `IInterface` (one pointer to a virtual
//! table), the table `IInterfaceVtbl`, the id constant `IInterface_iid` (a `TUID`), and a trait
//! `IInterfaceTrait` that has the interface's methods: it is implemented for every [`ComPtr`] and
//! [`ComRef`] of the interface or one derived from it, and by a host object's class to implement
//! the interface. (`FUnknown` has no trait: its methods are those of [`Unknown`].) Every
//! interface type implements [`Interface`], whose `IID` is the id as a [`Guid`].
//!
//! The bindings are generated and committed (`src/bindings.rs`); building this crate needs no SDK
//! and no libclang.
//!
//! # Layout
//!
//! Every struct and union carries compile-time assertions of its size, alignment and field
//! offsets, taken from clang's layout of the header for each supported target: 64-bit x86 and
//! ARM on Linux, macOS and Windows (the MSVC ABI). A mistranslated struct fails the build, and
//! so does any other target. Where the headers differ between platforms the bindings do too, by
//! `cfg`: the values of the result codes (`kResultOk` and the rest, which are the COM `HRESULT`s
//! on Windows) and the underlying type of the enums (`c_int` on Windows, `c_uint` elsewhere).
//! The byte order of a `TUID` differs on Windows too: see [`uid`].
//!
//! A run of C++ bit-fields is one field of bytes (`Midi2Controller::__bits0`), with `const fn`
//! getters and setters for each bit-field (`Midi2Controller::bank` and `set_bank`).
//!
//! # Interacting with COM objects
//!
//! [`ComPtr`] and [`ComRef`] call methods, cast between interfaces and manage reference counts;
//! [`Class`] and [`ComWrapper`] implement interfaces in Rust; [`PinnedWrapper`] does the same for
//! an object that the owner frees and no count does.
//!
//! # Threads
//!
//! [`ComPtr`] and [`ComRef`] are neither [`Send`] nor [`Sync`], and there is no blanket
//! implementation to make them so: which threads may call an interface's methods, and which may
//! hold the pointer, is the interface's rule (VST3 states it per interface: `IComponent` on the
//! main thread, `IAudioProcessor::process` on the audio thread, and so on), and a raw binding
//! cannot know it. The safe crate built on these bindings decides, and wraps a pointer in its
//! own type where a thread rule holds.
//!
//! # Reference counting
//!
//! COM objects are reference-counted. The [`ComPtr`] and [`ComRef`] smart pointers manage this
//! automatically where possible, but the function signatures generated for the interfaces still
//! pass COM objects as raw pointers, and care must be taken to handle ownership correctly when
//! converting between [`ComPtr`] or [`ComRef`] and raw pointers at these boundaries.
//!
//! The rules of thumb are:
//!
//! 1. When passing an interface pointer as a function parameter, use [`ComPtr::as_ptr`] or
//!    [`ComRef::as_ptr`]: the callee borrows it.
//! 2. When receiving an interface pointer as the return value of a function (or through an out
//!    parameter), use [`ComPtr::from_raw`]: the callee gave its reference to the caller.
//! 3. When receiving an interface pointer as a function parameter, use [`ComRef::from_raw`]. If
//!    the pointer is stored beyond the call, upgrade it with [`ComRef::to_com_ptr`].
//! 4. When returning an interface pointer from a function (or through an out parameter), use
//!    [`ComPtr::into_raw`]: the caller takes the reference.
//!
//! # Implementing COM interfaces from Rust
//!
//! Define a Rust type, implement the generated `...Trait` of each interface for it, and implement
//! [`Class`] with the set of interfaces as a tuple:
//!
//! ```
//! use tutti_vst3_sys::{Class, ComWrapper, Steinberg::*};
//!
//! struct Host;
//!
//! impl Class for Host {
//!     type Interfaces = (Vst::IHostApplication,);
//! }
//!
//! impl Vst::IHostApplicationTrait for Host {
//!     unsafe fn getName(&self, _name: *mut Vst::String128) -> tresult {
//!         kNotImplemented
//!     }
//!
//!     unsafe fn createInstance(
//!         &self,
//!         _cid: *mut TUID,
//!         _iid: *mut TUID,
//!         _obj: *mut *mut core::ffi::c_void,
//!     ) -> tresult {
//!         kNotImplemented
//!     }
//! }
//!
//! let host = ComWrapper::new(Host);
//! let ptr = host.to_com_ptr::<Vst::IHostApplication>().unwrap();
//! // `ptr` is the interface pointer to hand to a plugin.
//! # drop(ptr);
//! ```
//!
//! # Soundness contract of a host object
//!
//! [`ComWrapper::new`] builds one allocation holding a table of interface objects (one pointer
//! to a virtual table each) followed by the Rust value, and hands out pointers into it. What
//! keeps that sound:
//!
//! - **`'static`.** The value is `'static`: the object outlives any borrow, as a plugin may hold
//!   a pointer to it for as long as it likes.
//! - **Reference count.** The count is the strong count of the [`Arc`](std::sync::Arc) that owns
//!   the allocation; the [`ComWrapper`] is one reference. The object is dropped and freed when
//!   the last reference, the Rust one or a pointer's, is released.
//! - **`FUnknown` identity.** `queryInterface` for `FUnknown`'s id answers the same pointer from
//!   every interface of the object: the first interface of [`Class::Interfaces`]. A query for
//!   an interface's id, or for the id of a base interface of it, answers the pointer of the
//!   first interface that is or derives from it. A query for any other id fails with
//!   `kNoInterface` and writes null to `*obj`.
//! - **Any thread.** A plugin may call `addRef`, `release` and `queryInterface` on any thread, so
//!   the reference count is atomic and the last `release` may drop the value on a thread other
//!   than the one that created it. Methods of the interfaces may also be called from any thread
//!   the interface's rule allows. [`ComWrapper::new`] therefore requires a class that is
//!   `Send + Sync + 'static`, and the class synchronises its own state; state for one thread
//!   only belongs behind a type of the safe layer that checks the thread. The last `release` may
//!   come on the audio thread and then drops the value there: a host object that must not die on
//!   that thread is kept alive by a reference the host holds. The counts `addRef` and `release`
//!   answer are approximate under contention, as COM allows.
//! - **Not `Send` or `Sync`.** A [`ComPtr`] and a [`ComRef`] are neither: the object behind a
//!   pointer of an interface need not allow its methods on every thread, and the type cannot know.
//!   A [`ComWrapper`] is `Send` and `Sync` only for a class that is both. Each of these fails to
//!   compile:
//!
//!   ```compile_fail,E0277
//!   fn is_send<T: Send>() {}
//!   is_send::<tutti_vst3_sys::ComPtr<tutti_vst3_sys::Steinberg::FUnknown>>();
//!   ```
//!
//!   ```compile_fail,E0277
//!   fn is_sync<T: Sync>() {}
//!   is_sync::<tutti_vst3_sys::ComPtr<tutti_vst3_sys::Steinberg::FUnknown>>();
//!   ```
//!
//!   ```compile_fail,E0277
//!   fn is_send<T: Send>() {}
//!   is_send::<tutti_vst3_sys::ComRef<'static, tutti_vst3_sys::Steinberg::FUnknown>>();
//!   ```
//!
//!   ```compile_fail,E0277
//!   fn is_sync<T: Sync>() {}
//!   is_sync::<tutti_vst3_sys::ComRef<'static, tutti_vst3_sys::Steinberg::FUnknown>>();
//!   ```
//!
//!   ```compile_fail,E0277
//!   use std::cell::Cell;
//!   use tutti_vst3_sys::{Class, ComWrapper, Steinberg::Vst::IHostApplication};
//!
//!   struct NotSend(Cell<u32>);
//!   impl Class for NotSend {
//!       type Interfaces = (IHostApplication,);
//!   }
//!   fn is_send<T: Send>() {}
//!   is_send::<ComWrapper<NotSend>>();
//!   ```
//!
//!   The same checks pass for a class that is `Send + Sync`, so the failures above are the
//!   thread bounds and nothing else:
//!
//!   ```
//!   use tutti_vst3_sys::{Class, ComWrapper, Steinberg::Vst::IHostApplication};
//!
//!   struct Plain(std::sync::atomic::AtomicU32);
//!   impl Class for Plain {
//!       type Interfaces = (IHostApplication,);
//!   }
//!   fn is_send_sync<T: Send + Sync>() {}
//!   is_send_sync::<ComWrapper<Plain>>();
//!   ```
//! - **Panics.** A panic in a method of the class unwinds out of an `extern "system"` function
//!   and aborts the process. A class that must not abort catches it itself.
//!
//! # Trademarks
//!
//! VST is a registered trademark of Steinberg Media Technologies GmbH.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

mod com;
mod support;

#[rustfmt::skip]
#[allow(
    missing_docs,
    missing_debug_implementations,
    unreachable_pub,
    unsafe_op_in_unsafe_fn,
    clippy::all
)]
mod bindings;

pub use bindings::*;
pub use com::{
    Class, ComPtr, ComRef, ComWrapper, Construct, Guid, Header, Inherits, Interface, InterfaceList,
    MakeHeader, PinnedWrapper, SmartPtr, Unknown, Wrapper,
};
pub use support::uid;
