// Adapted from `com-scrape-types` (https://github.com/coupler-rs/vst3-rs), Copyright (c) Micah
// Johnston, MIT OR Apache-2.0; see NOTICE. Changes: `offset_of!`, `Debug`, edition 2024 `unsafe`
// blocks, the soundness contract is documented (see the crate docs).

use std::fmt;
use std::mem::{self, ManuallyDrop};
use std::ops::Deref;
use std::sync::Arc;

use super::{ComPtr, ComRef, Guid, Interface};

/// What a [`ComWrapper`] needs of the allocation that holds a class: where the header and the
/// value are, and the reference count.
///
/// The generated virtual tables are written against this trait, so that they do not hard-code any
/// reference counting or layout. [`ComWrapper`] and [`PinnedWrapper`](super::PinnedWrapper) are the
/// implementations.
///
/// # Safety
///
/// The implementation must keep the contract of each method: the generated virtual tables
/// build their `SAFETY` arguments on it.
pub unsafe trait Wrapper<C: Class + ?Sized> {
    /// Given a pointer to an object's header, returns a pointer to the object itself.
    ///
    /// # Safety
    ///
    /// `ptr` must point to the header of a live object.
    unsafe fn data_from_header(ptr: *mut Header<C>) -> *mut C;

    /// Given a pointer to an object, returns a pointer to the object's header.
    ///
    /// # Safety
    ///
    /// `ptr` must point to a live object.
    unsafe fn header_from_data(ptr: *mut C) -> *mut Header<C>;

    /// Increments the reference count of an object and returns the resulting count. Under
    /// contention the count is approximate, as COM allows: it is for diagnostics only.
    ///
    /// # Safety
    ///
    /// `ptr` must point to a live object.
    unsafe fn add_ref(ptr: *mut C) -> usize;

    /// Decrements the reference count of an object and returns the resulting count. The object
    /// is dropped and freed when the count reaches zero, for an implementation that frees by count
    /// (`ComWrapper`); `PinnedWrapper`'s never frees and tolerates a caller that owns no reference.
    ///
    /// # Safety
    ///
    /// `ptr` must point to a live object, and the caller must own one of its references.
    unsafe fn release(ptr: *mut C) -> usize;
}

/// Generates the virtual table and base class object for a given class and interface.
///
/// The `W` parameter is the wrapper type that provides reference counting and the class layout.
/// The `OFFSET` parameter is the offset, within the header, at which the constructed base class
/// object is located.
///
/// This trait is used in the implementations of [`MakeHeader`] for tuples of interfaces. The
/// interface types of the bindings implement it.
///
/// # Safety
///
/// When `I::OBJ` is reinterpreted as `*const I::Vtbl` (see [`Interface`]), it must be a valid
/// pointer to an instance of `I::Vtbl`.
pub unsafe trait Construct<C: Class, W: Wrapper<C>, const OFFSET: isize>: Interface {
    /// The generated base class object.
    const OBJ: Self;
}

/// A list of COM interfaces implemented by a Rust type.
///
/// Provides a header type with a base class object for each interface in the list, and a way to
/// ask whether an interface is a member of the list and, if so, at what offset its base class
/// object is in the header.
///
/// This trait is implemented for tuples of one to fifteen interface types.
///
/// # Safety
///
/// If `L::query(I::IID)` returns `Some(offset)` for an [`Interface`] `I`, then whenever
/// `ptr: *mut L::Header` points to a valid instance of `L::Header`,
/// `(ptr as *mut u8).offset(offset) as *mut I` must point to a valid instance of `I`.
pub unsafe trait InterfaceList {
    /// Header type containing a base class object for each of the interfaces in the list.
    type Header;

    /// If an interface in the list has the id `iid`, or derives from the interface that does,
    /// returns the offset of the first such interface's base class object within
    /// [`Self::Header`](InterfaceList::Header). That interface is the first in the list for
    /// `FUnknown`'s id, which is how every interface of an object answers `FUnknown` with the
    /// same pointer.
    fn query(iid: &Guid) -> Option<isize>;
}

/// Generates the object header for a given class and list of interfaces.
///
/// Implemented for tuples of interface types; [`ComWrapper`] uses it to construct the object
/// header for a Rust value.
///
/// # Safety
///
/// If `L::query(I::IID)` returns `Some(offset)` for an [`Interface`] `I` (see [`InterfaceList`]),
/// the `I` value at offset `offset` within `L::Header` must (when reinterpreted as
/// `*const I::Vtbl`) be a valid pointer to an instance of `I::Vtbl`.
pub unsafe trait MakeHeader<C, W>: InterfaceList
where
    C: Class,
    W: Wrapper<C>,
{
    /// The header: the base class objects, each pointing at a static virtual table.
    const HEADER: Self::Header;
}

/// A Rust type that defines a COM class.
///
/// Must be implemented for a type to be used with [`ComWrapper`]. See the
/// [crate docs](crate#soundness-contract-of-a-host-object) for what a class may rely on.
pub trait Class {
    /// The list of interfaces implemented by this Rust type, as a tuple of one to fifteen.
    /// The first is the object's `FUnknown` identity.
    type Interfaces: InterfaceList;
}

/// The object header of a [`Class`]: the base class object of each of its interfaces.
pub type Header<C> = <<C as Class>::Interfaces as InterfaceList>::Header;

macro_rules! interface_list {
    ($header:ident, $($interface:ident $index:tt),*) => {
        /// The header of a class with this many interfaces.
        #[repr(C)]
        pub struct $header<$($interface),*>($($interface),*);

        impl<$($interface),*> fmt::Debug for $header<$($interface),*> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($header)).finish_non_exhaustive()
            }
        }

        // SAFETY: every `Interface` is one pointer wide, so the interface at index `i` is at
        // byte offset `i * size_of::<*mut ()>()` of the `repr(C)` header.
        unsafe impl<$($interface: Interface),*> InterfaceList for ($($interface,)*) {
            type Header = $header<$($interface),*>;

            fn query(iid: &Guid) -> Option<isize> {
                $(
                    if $interface::inherits(iid) {
                        return Some($index * mem::size_of::<*mut ()>() as isize);
                    }
                )*

                None
            }
        }

        // SAFETY: each member's `OBJ` is a valid instance whose vtable pointer is valid.
        unsafe impl<C, W $(, $interface)*> MakeHeader<C, W> for ($($interface,)*)
        where
            C: Class,
            W: Wrapper<C>,
            $($interface: Construct<C, W, { $index * mem::size_of::<*mut ()>() as isize }>,)*
        {
            const HEADER: Self::Header = $header($($interface::OBJ),*);
        }
    }
}

interface_list!(Header1, I0 0);
interface_list!(Header2, I0 0, I1 1);
interface_list!(Header3, I0 0, I1 1, I2 2);
interface_list!(Header4, I0 0, I1 1, I2 2, I3 3);
interface_list!(Header5, I0 0, I1 1, I2 2, I3 3, I4 4);
interface_list!(Header6, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5);
interface_list!(Header7, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6);
interface_list!(Header8, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7);
interface_list!(Header9, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8);
interface_list!(Header10, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9);
interface_list!(Header11, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9, I10 10);
interface_list!(Header12, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9, I10 10, I11 11);
interface_list!(Header13, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9, I10 10, I11 11, I12 12);
interface_list!(Header14, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9, I10 10, I11 11, I12 12, I13 13);
interface_list!(Header15, I0 0, I1 1, I2 2, I3 3, I4 4, I5 5, I6 6, I7 7, I8 8, I9 9, I10 10, I11 11, I12 12, I13 13, I14 14);

/// The allocation of a host object: the header the plugin sees, then the Rust value.
#[repr(C)]
struct ComWrapperInner<C: Class> {
    header: Header<C>,
    data: C,
}

/// A reference-counted COM object built from a Rust value.
///
/// A `ComWrapper` is an owning reference to the object: it releases one reference when it goes
/// out of scope. See the [crate docs](crate#soundness-contract-of-a-host-object) for the
/// contract the object keeps.
pub struct ComWrapper<C: Class> {
    inner: Arc<ComWrapperInner<C>>,
}

impl<C: Class> Clone for ComWrapper<C> {
    fn clone(&self) -> ComWrapper<C> {
        ComWrapper {
            inner: self.inner.clone(),
        }
    }
}

impl<C: Class> fmt::Debug for ComWrapper<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ComWrapper")
            .field(&Arc::as_ptr(&self.inner))
            .finish()
    }
}

// SAFETY: the header is immutable data (pointers to static virtual tables); the reference count
// is atomic; the value is reached from any thread that holds a pointer, so it must be `Send`
// (it may be dropped on any thread) and `Sync` (its methods may be called from any thread).
unsafe impl<C: Class + Send + Sync> Send for ComWrapper<C> {}
// SAFETY: as for `Send`.
unsafe impl<C: Class + Send + Sync> Sync for ComWrapper<C> {}

impl<C: Class> Deref for ComWrapper<C> {
    type Target = C;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.inner.data
    }
}

impl<C: Class> ComWrapper<C> {
    /// The allocation a pointer to the value is in.
    ///
    /// # Safety
    ///
    /// `ptr` must point to the value of a live `ComWrapper` allocation.
    #[inline]
    unsafe fn inner_from_data(ptr: *mut C) -> *const ComWrapperInner<C> {
        // SAFETY: `ptr` is `data_offset` bytes into the allocation, which is `repr(C)`.
        unsafe {
            ptr.byte_sub(mem::offset_of!(ComWrapperInner<C>, data)) as *const ComWrapperInner<C>
        }
    }
}

// SAFETY: the methods keep the contracts the trait states: they are the layout of
// `ComWrapperInner` and the strong count of its `Arc`.
unsafe impl<C: Class> Wrapper<C> for ComWrapper<C> {
    #[inline]
    unsafe fn data_from_header(ptr: *mut Header<C>) -> *mut C {
        // SAFETY: the header is `header_offset` bytes into a live `repr(C)` allocation, and the
        // value `data_offset`.
        unsafe {
            ptr.byte_sub(mem::offset_of!(ComWrapperInner<C>, header))
                .byte_add(mem::offset_of!(ComWrapperInner<C>, data)) as *mut C
        }
    }

    #[inline]
    unsafe fn header_from_data(ptr: *mut C) -> *mut Header<C> {
        // SAFETY: as for `data_from_header`.
        unsafe {
            ptr.byte_sub(mem::offset_of!(ComWrapperInner<C>, data))
                .byte_add(mem::offset_of!(ComWrapperInner<C>, header)) as *mut Header<C>
        }
    }

    #[inline]
    unsafe fn add_ref(ptr: *mut C) -> usize {
        // SAFETY: `ptr` is in a live `Arc` allocation, so its strong count is at least one and
        // `increment_strong_count` is valid; the `Arc` made to read the count is not dropped.
        unsafe {
            let inner = Self::inner_from_data(ptr);
            Arc::increment_strong_count(inner);
            Arc::strong_count(&ManuallyDrop::new(Arc::from_raw(inner)))
        }
    }

    #[inline]
    unsafe fn release(ptr: *mut C) -> usize {
        // SAFETY: `ptr` is in a live `Arc` allocation of which the caller owns one strong count,
        // which the `Arc` made here takes over and drops.
        unsafe {
            let arc = Arc::from_raw(Self::inner_from_data(ptr));
            let remaining = Arc::strong_count(&arc) - 1;
            drop(arc);
            remaining
        }
    }
}

impl<C: Class> ComWrapper<C> {
    /// Allocates an object and its header and moves `data` into it.
    ///
    /// The count starts at one: this `ComWrapper`.
    ///
    /// The class must be `Send + Sync + 'static`: a plugin holds raw pointers to the object and
    /// may call its methods, `addRef` and `release` from any thread, and the last `release` drops
    /// the value on the thread it is called on. A class with state that only one thread may touch
    /// (a `Cell`, a `RefCell`, a main-thread-only handle) is refused:
    ///
    /// ```compile_fail,E0277
    /// use std::cell::Cell;
    /// use tutti_vst3_sys::{Class, ComWrapper, Steinberg::Vst::IHostApplication};
    ///
    /// struct NotSync(Cell<u32>);
    /// impl Class for NotSync {
    ///     type Interfaces = (IHostApplication,);
    /// }
    /// // `NotSync` is neither `Send` nor `Sync`.
    /// let _ = ComWrapper::new(NotSync(Cell::new(0)));
    /// ```
    ///
    /// Such state belongs behind a type that checks the thread, in the safe layer.
    ///
    /// The last reference may be released on any thread the plugin chooses, the audio thread
    /// included, and that thread then runs the value's `Drop` and frees the allocation. An object
    /// that must not die there is kept alive by the host holding a reference of its own.
    #[inline]
    pub fn new(data: C) -> ComWrapper<C>
    where
        C: Send + Sync + 'static,
        C::Interfaces: MakeHeader<C, Self>,
    {
        ComWrapper {
            inner: Arc::new(ComWrapperInner {
                header: C::Interfaces::HEADER,
                data,
            }),
        }
    }

    /// The reference count: this wrapper and every pointer handed out and not yet released.
    #[inline]
    pub fn ref_count(&self) -> usize {
        Arc::strong_count(&self.inner)
    }

    /// If `I` is in the class's interface list, or is a base of one, a [`ComRef`] to the object
    /// as that interface. Performs no reference counting.
    #[inline]
    pub fn as_com_ref<I: Interface>(&self) -> Option<ComRef<'_, I>> {
        let offset = C::Interfaces::query(&I::IID)?;
        let wrapper_ptr = Arc::as_ptr(&self.inner);
        // SAFETY: `query` answers the offset of an `I` (or an interface that derives from `I`)
        // in the header, which is `header_offset` bytes into the allocation; it is non-null and
        // lives as long as `self`.
        unsafe {
            let interface_ptr = wrapper_ptr
                .byte_add(mem::offset_of!(ComWrapperInner<C>, header))
                .byte_offset(offset) as *mut I;
            Some(ComRef::from_raw_unchecked(interface_ptr))
        }
    }

    /// If `I` is in the class's interface list, or is a base of one, a [`ComPtr`] to the object
    /// as that interface. The reference count is incremented.
    #[inline]
    pub fn to_com_ptr<I: Interface>(&self) -> Option<ComPtr<I>> {
        let reference = self.as_com_ref::<I>()?;
        Some(reference.to_com_ptr())
    }
}
