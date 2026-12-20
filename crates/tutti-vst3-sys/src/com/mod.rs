// Adapted from `com-scrape-types` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah
// Johnston, MIT OR Apache-2.0; see NOTICE. Changes: no `Send`/`Sync` for `ComPtr` and `ComRef`,
// a failed `queryInterface` writes null, edition 2024 `unsafe` blocks, the soundness contract of
// host objects is documented.

//! Support for the generated bindings: COM smart pointers and host objects. The crate docs describe
//! them: reference counting, threads, and the contract of a host object.

mod class;
mod pinned;
mod ptr;

pub use class::{Class, ComWrapper, Construct, Header, InterfaceList, MakeHeader, Wrapper};
pub use pinned::PinnedWrapper;
pub use ptr::{ComPtr, ComRef, SmartPtr};

use std::ffi::c_void;

/// A 16-byte unique identifier for a COM interface: the bytes of a `TUID`, as they are in memory
/// on the target (see [`uid`](crate::uid)).
pub type Guid = [u8; 16];

/// Implemented by interfaces that derive from `FUnknown`.
///
/// `FUnknown` is the base interface of all COM objects. It provides reference counting
/// ([`add_ref`](Self::add_ref) and [`release`](Self::release)) and dynamic casting between
/// interface types ([`query_interface`](Self::query_interface)).
///
/// All interface types in the bindings implement this trait.
pub trait Unknown {
    /// Checks if an object implements the interface identified by `iid`, and if so, returns a
    /// pointer for that interface and increments the object's reference count.
    ///
    /// # Safety
    ///
    /// `this` must point to a live object of this interface.
    unsafe fn query_interface(this: *mut Self, iid: &Guid) -> Option<*mut c_void>;

    /// Increments an object's reference count and returns the resulting count.
    ///
    /// # Safety
    ///
    /// `this` must point to a live object of this interface.
    unsafe fn add_ref(this: *mut Self) -> usize;

    /// Decrements an object's reference count and returns the resulting count. The object may be
    /// freed.
    ///
    /// # Safety
    ///
    /// `this` must point to a live object of this interface, and the caller must own one of its
    /// references.
    unsafe fn release(this: *mut Self) -> usize;
}

/// Implemented by all COM interface types.
///
/// # Safety
///
/// If a type `I` implements `Interface`, it must have the same layout as the pointer type
/// `*const I::Vtbl`.
///
/// If `I::inherits(J::IID)` returns `true`, then the layout of `J::Vtbl` must be a prefix of the
/// layout of `I::Vtbl`, i.e. a valid pointer to an instance of `I::Vtbl` must also be a valid
/// pointer to an instance of `J::Vtbl`.
pub unsafe trait Interface: Unknown {
    /// The type of the virtual method table for this interface.
    type Vtbl;

    /// The unique identifier ([`Guid`]) of the interface.
    const IID: Guid;

    /// Returns `true` if this interface transitively inherits from the interface identified by
    /// `iid`, or is it.
    ///
    /// This has safety implications; see the documentation of [`Interface`].
    fn inherits(iid: &Guid) -> bool;
}

/// The "is-a" relationship of interfaces.
///
/// If interface `I` implements `Inherits<J>`, it is valid to cast a pointer of type `*mut I` to a
/// pointer of type `*mut J` and to call any of `J`'s methods through it.
///
/// The relation is reflexive and transitive: `I: Inherits<I>`, and if `I: Inherits<J>` and
/// `J: Inherits<K>` then `I: Inherits<K>`. Only the generated bindings implement it.
///
/// # Safety
///
/// All of [`Interface`]'s requirements apply. In addition, if `I` implements `Inherits<J>`, the
/// layout of `J::Vtbl` must be a prefix of the layout of `I::Vtbl`.
pub unsafe trait Inherits<I: Interface>: Interface {}

// SAFETY: `I::Vtbl` is trivially a prefix of itself.
unsafe impl<I: Interface> Inherits<I> for I {}
