// Original to this repository; the layout and interface-list machinery are those of `ComWrapper`
// (see `class.rs`, adapted from `com-scrape-types`, see NOTICE).

use std::fmt;
use std::mem;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::{Class, ComPtr, ComRef, Header, Interface, InterfaceList, MakeHeader, Wrapper};

/// The allocation of a pinned object: the header the plugin sees, the count, whether the count
/// ever moved, then the Rust value.
#[repr(C)]
struct PinnedInner<C: Class> {
    header: Header<C>,
    count: AtomicUsize,
    touched: AtomicBool,
    data: C,
}

/// A COM object built from a Rust value whose lifetime the owner decides, not the reference
/// count.
///
/// The object has the layout of a [`ComWrapper`](super::ComWrapper)'s: a header of interface
/// objects, then the value, behind one heap allocation that never moves. It differs in what the
/// reference count means. `addRef` and `release` (from a plugin, or from a [`ComPtr`]) only move
/// a counter, and **a count never frees**; the `PinnedWrapper`, which owns the allocation
/// exclusively, frees it when it is dropped, whatever the count says. The type is for objects a
/// plugin receives for the length of one call (the process-time lists and streams) and may
/// misuse: a plugin that releases one reference too many, or never releases one, cannot free the
/// object under the host or leak it.
///
/// # Contract
///
/// - **The count.** [`ref_count`](Self::ref_count) starts at one (the owner) and every pointer
///   handed out by [`to_com_ptr`](Self::to_com_ptr) or a `queryInterface` adds one. It is
///   evidence of who still holds the object, not proof, and decides nothing here. It saturates at zero: a `release`
///   with the count at zero leaves it at zero and answers zero, and `addRef` saturates at
///   `usize::MAX`. Over-release (more releases than references) and under-release (a reference
///   never released) are therefore both harmless to memory: the first leaves a count that reads
///   too low, the second one that reads too high, and the object stays readable and callable
///   until the owner drops it.
/// - **Whether the count moved.** Because the count cannot say *who* holds a reference (one
///   stray `release` from one part of a plugin cancels a real `addRef` from another),
///   [`count_touched`](Self::count_touched) is the reading an owner decides from: it turns true,
///   and stays true, at the first `addRef` (a `queryInterface` that answers an interface adds
///   one) or the first `release` with the count at zero. An object handed out only through
///   [`as_com_ref`](Self::as_com_ref) to a plugin that follows the COM rules for an object it was
///   lent for one call never touches it; an owner that frees only an untouched object never
///   frees one a plugin may still reach through a counted reference. The owner's own
///   [`to_com_ptr`](Self::to_com_ptr) touches it too.
/// - **The owner frees.** Dropping the `PinnedWrapper` drops the value and frees the allocation
///   exactly once, on the dropping thread, even if pointers are outstanding. A [`ComPtr`] or a
///   raw interface pointer used after that is a use after free: **a plugin keeping a pointer
///   past the owner's drop is the caller's to prevent**. This type cannot do it; the object's
///   class is expected to be made inert first (its methods answer a refusal and touch nothing)
///   by the safe layer that owns the `PinnedWrapper`, and the owner is dropped only after the
///   plugin has released the object or is gone. A `PinnedWrapper` is not `Clone`.
/// - **Threads.** A plugin may call `addRef`, `release` and `queryInterface` on any thread; the
///   counter is atomic and a call touches nothing else, so they are safe from every thread and
///   never wait or allocate. The class is `Send + Sync + 'static`, as for `ComWrapper`, because
///   its methods may be called from any thread the interface's rule allows. The value is
///   dropped on the owner's thread, never by a plugin's call.
pub struct PinnedWrapper<C: Class> {
    inner: NonNull<PinnedInner<C>>,
}

// SAFETY: the `PinnedWrapper` owns its allocation as a `Box` does; the header is immutable data
// (pointers to static virtual tables), the count is atomic, and the value is reached from any
// thread that holds a pointer, so it must be `Send` (it is dropped on the owner's thread, which
// may differ from the creating one) and `Sync` (its methods may be called from any thread).
unsafe impl<C: Class + Send + Sync> Send for PinnedWrapper<C> {}
// SAFETY: as for `Send`; `&PinnedWrapper` reads the count atomically and hands out `&C`.
unsafe impl<C: Class + Send + Sync> Sync for PinnedWrapper<C> {}

impl<C: Class> fmt::Debug for PinnedWrapper<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PinnedWrapper")
            .field(&self.inner.as_ptr())
            .finish()
    }
}

impl<C: Class> Deref for PinnedWrapper<C> {
    type Target = C;

    #[inline]
    fn deref(&self) -> &C {
        // SAFETY: `inner` points to a live allocation until `drop`; the value is never moved.
        unsafe { &(*self.inner.as_ptr()).data }
    }
}

impl<C: Class> Drop for PinnedWrapper<C> {
    fn drop(&mut self) {
        // SAFETY: `inner` came from `Box::into_raw` in `new`, the owner is the only holder of
        // the allocation's lifetime and this is its only drop.
        drop(unsafe { Box::from_raw(self.inner.as_ptr()) });
    }
}

impl<C: Class> PinnedWrapper<C> {
    /// The allocation a pointer to the value is in.
    ///
    /// # Safety
    ///
    /// `ptr` must point to the value of a live `PinnedWrapper` allocation.
    #[inline]
    unsafe fn inner_from_data(ptr: *mut C) -> *mut PinnedInner<C> {
        // SAFETY: `ptr` is `data` offset bytes into the `repr(C)` allocation.
        unsafe { ptr.byte_sub(mem::offset_of!(PinnedInner<C>, data)) as *mut PinnedInner<C> }
    }

    /// Allocates an object and its header and moves `data` into it. The count starts at one: the
    /// owner.
    ///
    /// The class must be `Send + Sync + 'static`, for the reasons of
    /// [`ComWrapper::new`](super::ComWrapper::new): a plugin holds raw pointers to the object
    /// and may call its methods from any thread, for as long as it likes. Unlike a
    /// `ComWrapper`, the value is dropped only by the owner:
    ///
    /// ```compile_fail,E0277
    /// use std::cell::Cell;
    /// use tutti_vst3_sys::{Class, PinnedWrapper, Steinberg::Vst::IHostApplication};
    ///
    /// struct NotSync(Cell<u32>);
    /// impl Class for NotSync {
    ///     type Interfaces = (IHostApplication,);
    /// }
    /// let _ = PinnedWrapper::new(NotSync(Cell::new(0)));
    /// ```
    #[inline]
    pub fn new(data: C) -> PinnedWrapper<C>
    where
        C: Send + Sync + 'static,
        C::Interfaces: MakeHeader<C, Self>,
    {
        let inner = Box::new(PinnedInner {
            header: C::Interfaces::HEADER,
            count: AtomicUsize::new(1),
            touched: AtomicBool::new(false),
            data,
        });
        PinnedWrapper {
            inner: NonNull::from(Box::leak(inner)),
        }
    }

    /// The reference count: the owner and every pointer handed out and not yet released. See the
    /// [type docs](Self) for what it means: it saturates at zero and frees nothing.
    ///
    /// What a thread did with the object before a `release` that this count includes has happened
    /// before this returns, so an owner that frees on the strength of this count does not race those
    /// uses. The count does not say that nobody else can reach the object: see the type docs.
    #[inline]
    pub fn ref_count(&self) -> usize {
        // SAFETY: `inner` points to a live allocation.
        unsafe { (*self.inner.as_ptr()).count.load(Ordering::Acquire) }
    }

    /// Whether the count has ever moved: true, for good, from the first `addRef` or the first
    /// `release` past zero. See the [type docs](Self): this, not [`ref_count`](Self::ref_count),
    /// says whether a plugin may hold a counted reference.
    #[inline]
    pub fn count_touched(&self) -> bool {
        // SAFETY: `inner` points to a live allocation.
        unsafe { (*self.inner.as_ptr()).touched.load(Ordering::Acquire) }
    }

    /// If `I` is in the class's interface list, or is a base of one, a [`ComRef`] to the object
    /// as that interface. Performs no reference counting.
    #[inline]
    pub fn as_com_ref<I: Interface>(&self) -> Option<ComRef<'_, I>> {
        let offset = C::Interfaces::query(&I::IID)?;
        // SAFETY: `query` answers the offset of an `I` (or an interface that derives from `I`)
        // in the header, which is `header` offset bytes into the allocation; it is non-null and
        // lives as long as `self`.
        unsafe {
            let interface_ptr = self
                .inner
                .as_ptr()
                .byte_add(mem::offset_of!(PinnedInner<C>, header))
                .byte_offset(offset) as *mut I;
            Some(ComRef::from_raw_unchecked(interface_ptr))
        }
    }

    /// If `I` is in the class's interface list, or is a base of one, a [`ComPtr`] to the object
    /// as that interface. The count is incremented, and the `ComPtr`'s drop decrements it: it
    /// never frees. The `ComPtr` must not outlive this `PinnedWrapper`.
    #[inline]
    pub fn to_com_ptr<I: Interface>(&self) -> Option<ComPtr<I>> {
        let reference = self.as_com_ref::<I>()?;
        Some(reference.to_com_ptr())
    }
}

// SAFETY: the methods keep the contracts the trait states: they are the layout of `PinnedInner`
// and its atomic count; `release` never frees, so it is safe for any caller, owner of a
// reference or not.
unsafe impl<C: Class> Wrapper<C> for PinnedWrapper<C> {
    #[inline]
    unsafe fn data_from_header(ptr: *mut Header<C>) -> *mut C {
        // SAFETY: the header is `header` offset bytes into a live `repr(C)` allocation, and the
        // value `data` offset.
        unsafe {
            ptr.byte_sub(mem::offset_of!(PinnedInner<C>, header))
                .byte_add(mem::offset_of!(PinnedInner<C>, data)) as *mut C
        }
    }

    #[inline]
    unsafe fn header_from_data(ptr: *mut C) -> *mut Header<C> {
        // SAFETY: as for `data_from_header`.
        unsafe {
            ptr.byte_sub(mem::offset_of!(PinnedInner<C>, data))
                .byte_add(mem::offset_of!(PinnedInner<C>, header)) as *mut Header<C>
        }
    }

    #[inline]
    unsafe fn add_ref(ptr: *mut C) -> usize {
        // SAFETY: `ptr` is in a live allocation, whose count and flag are atomic.
        let inner = unsafe { &*Self::inner_from_data(ptr) };
        inner.touched.store(true, Ordering::Release);
        match inner
            .count
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        {
            Ok(before) => before + 1,
            Err(saturated) => saturated,
        }
    }

    #[inline]
    unsafe fn release(ptr: *mut C) -> usize {
        // SAFETY: `ptr` is in a live allocation, whose count and flag are atomic.
        let inner = unsafe { &*Self::inner_from_data(ptr) };
        match inner
            .count
            // `Release`, as `Arc` does: the owner frees the object after it has read the count.
            .try_update(Ordering::Release, Ordering::Relaxed, |n| n.checked_sub(1))
        {
            Ok(before) => before - 1,
            Err(zero) => {
                inner.touched.store(true, Ordering::Release);
                zero
            }
        }
    }
}
