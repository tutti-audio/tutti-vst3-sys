// Adapted from `com-scrape-types` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah
// Johnston, MIT OR Apache-2.0; see NOTICE. Changes: no `Send`/`Sync`, `Debug`, edition 2024
// `unsafe` blocks.

use std::fmt;
use std::marker::PhantomData;
use std::mem;
use std::ptr::NonNull;

use super::{Inherits, Interface};

/// A smart pointer to a COM object: [`ComPtr`] or [`ComRef`].
///
/// The generated bindings use it to implement each interface's trait for every smart pointer
/// whose target derives from that interface, which is what makes the methods of `IInterface`
/// callable on a `ComPtr<IInterface>` or on a `ComPtr` of any interface derived from it.
pub trait SmartPtr {
    /// The interface type pointed to by this smart pointer.
    type Target;

    /// The raw pointer held by this smart pointer.
    fn ptr(&self) -> *mut Self::Target;
}

/// A non-owning smart pointer to a COM object.
///
/// A `ComRef<'a, I>` is a borrowed reference to a COM object that implements `I`. Unlike
/// [`ComPtr`], it does not manage the reference count: it does *not* call `release` when it goes
/// out of scope.
///
/// A `ComRef` is neither `Send` nor `Sync`: see [the crate docs](crate#threads).
pub struct ComRef<'a, I: Interface> {
    ptr: NonNull<I>,
    _marker: PhantomData<&'a I>,
}

impl<I: Interface> SmartPtr for ComRef<'_, I> {
    type Target = I;

    #[inline]
    fn ptr(&self) -> *mut I {
        self.ptr.as_ptr()
    }
}

impl<I: Interface> Copy for ComRef<'_, I> {}

impl<I: Interface> Clone for ComRef<'_, I> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<I: Interface> fmt::Debug for ComRef<'_, I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ComRef").field(&self.ptr).finish()
    }
}

impl<'a, I: Interface> ComRef<'a, I> {
    /// The wrapped interface pointer. Performs no reference counting.
    #[inline]
    pub fn as_ptr(&self) -> *mut I {
        self.ptr.as_ptr()
    }

    /// Creates a `ComRef` from a raw interface pointer, or `None` if it is null. Performs no
    /// reference counting.
    ///
    /// # Safety
    ///
    /// If `ptr` is non-null it must point to a live object of interface `I`: a valid `I`, whose
    /// first word is, in turn, a valid pointer to `I::Vtbl`. The object must stay alive for `'a`.
    #[inline]
    pub unsafe fn from_raw(ptr: *mut I) -> Option<ComRef<'a, I>> {
        NonNull::new(ptr).map(|ptr| ComRef {
            ptr,
            _marker: PhantomData,
        })
    }

    /// Creates a `ComRef` from a non-null raw interface pointer. Performs no reference counting.
    ///
    /// # Safety
    ///
    /// `ptr` must be non-null and satisfy the requirements of [`from_raw`](Self::from_raw).
    #[inline]
    pub unsafe fn from_raw_unchecked(ptr: *mut I) -> ComRef<'a, I> {
        ComRef {
            // SAFETY: the caller guarantees `ptr` is non-null.
            ptr: unsafe { NonNull::new_unchecked(ptr) },
            _marker: PhantomData,
        }
    }

    /// Upgrades to a [`ComPtr`], incrementing the object's reference count.
    #[inline]
    pub fn to_com_ptr(&self) -> ComPtr<I> {
        let ptr = self.ptr.as_ptr();
        // SAFETY: a `ComRef` points to a live object of interface `I`.
        unsafe {
            I::add_ref(ptr);
        }
        ComPtr { ptr: self.ptr }
    }

    /// Casts from an interface to one it derives from. Performs no reference counting.
    #[inline]
    pub fn upcast<J: Interface>(self) -> ComRef<'a, J>
    where
        I: Inherits<J>,
    {
        // SAFETY: `I: Inherits<J>` makes the pointer a valid `J`, and it is non-null.
        unsafe { ComRef::from_raw_unchecked(self.as_ptr() as *mut J) }
    }

    /// Asks the object for another interface, returning an owning pointer if it has it. On
    /// success the object's reference count is incremented.
    #[inline]
    pub fn cast<J: Interface>(&self) -> Option<ComPtr<J>> {
        // SAFETY: a `ComRef` points to a live object of interface `I`; a successful query
        // answers an owned pointer to a `J`.
        unsafe {
            let ptr = I::query_interface(self.ptr.as_ptr(), &J::IID)?;
            ComPtr::from_raw(ptr as *mut J)
        }
    }
}

/// An owning smart pointer to a COM object.
///
/// A `ComPtr<I>` owns one reference to a COM object that implements `I`: it calls `release` when
/// it is dropped and `addRef` when it is cloned.
///
/// A `ComPtr` is neither `Send` nor `Sync`: see [the crate docs](crate#threads).
pub struct ComPtr<I: Interface> {
    ptr: NonNull<I>,
}

impl<I: Interface> SmartPtr for ComPtr<I> {
    type Target = I;

    #[inline]
    fn ptr(&self) -> *mut I {
        self.ptr.as_ptr()
    }
}

impl<I: Interface> Clone for ComPtr<I> {
    #[inline]
    fn clone(&self) -> ComPtr<I> {
        // SAFETY: a `ComPtr` points to a live object of interface `I`.
        unsafe {
            I::add_ref(self.ptr.as_ptr());
        }

        ComPtr { ptr: self.ptr }
    }
}

impl<I: Interface> fmt::Debug for ComPtr<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ComPtr").field(&self.ptr).finish()
    }
}

impl<I: Interface> Drop for ComPtr<I> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the `ComPtr` owns one reference to a live object of interface `I`.
        unsafe {
            I::release(self.ptr.as_ptr());
        }
    }
}

impl<I: Interface> ComPtr<I> {
    /// The wrapped interface pointer. Performs no reference counting.
    #[inline]
    pub fn as_ptr(&self) -> *mut I {
        self.ptr.as_ptr()
    }

    /// Takes ownership of a raw interface pointer, or returns `None` if it is null. The
    /// resulting `ComPtr` releases one reference when it is dropped.
    ///
    /// # Safety
    ///
    /// If `ptr` is non-null it must point to a live object of interface `I`: a valid `I`, whose
    /// first word is, in turn, a valid pointer to `I::Vtbl`. The caller must own one reference to
    /// the object and give it to the `ComPtr`.
    #[inline]
    pub unsafe fn from_raw(ptr: *mut I) -> Option<ComPtr<I>> {
        NonNull::new(ptr).map(|ptr| ComPtr { ptr })
    }

    /// Takes ownership of a non-null raw interface pointer.
    ///
    /// # Safety
    ///
    /// `ptr` must be non-null and satisfy the requirements of [`from_raw`](Self::from_raw).
    #[inline]
    pub unsafe fn from_raw_unchecked(ptr: *mut I) -> ComPtr<I> {
        ComPtr {
            // SAFETY: the caller guarantees `ptr` is non-null.
            ptr: unsafe { NonNull::new_unchecked(ptr) },
        }
    }

    /// Gives up the reference: returns the wrapped pointer without releasing it.
    #[inline]
    pub fn into_raw(self) -> *mut I {
        let ptr = self.ptr.as_ptr();
        mem::forget(self);
        ptr
    }

    /// A [`ComRef`] to the same object, borrowing this pointer. Performs no reference counting.
    #[inline]
    pub fn as_com_ref(&self) -> ComRef<'_, I> {
        ComRef {
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }

    /// Casts from an interface to one it derives from. Performs no reference counting.
    #[inline]
    pub fn upcast<J: Interface>(self) -> ComPtr<J>
    where
        I: Inherits<J>,
    {
        // SAFETY: `I: Inherits<J>` makes the pointer a valid `J`, it is non-null, and the
        // reference moves to the result.
        unsafe { ComPtr::from_raw_unchecked(self.into_raw() as *mut J) }
    }

    /// Asks the object for another interface, returning an owning pointer if it has it. On
    /// success the object's reference count is incremented.
    #[inline]
    pub fn cast<J: Interface>(&self) -> Option<ComPtr<J>> {
        self.as_com_ref().cast()
    }
}
