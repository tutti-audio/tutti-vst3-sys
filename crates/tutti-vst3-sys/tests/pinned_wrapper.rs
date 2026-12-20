//! Host objects built with `PinnedWrapper`: the count never frees, the owner's drop does.

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tutti_vst3_sys::Steinberg::Vst::{
    IComponent_iid, IComponentHandler, IComponentHandlerTrait, IHostApplication,
    IHostApplication_iid, IHostApplicationTrait, ParamID, ParamValue, String128,
};
use tutti_vst3_sys::Steinberg::{
    FUnknown, FUnknownVtbl, IPlugFrame, IPlugFrameTrait, IPlugView, TUID, ViewRect, int32,
    kInvalidArgument, kNoInterface, kNotImplemented, kResultOk, tresult,
};
use tutti_vst3_sys::{Class, ComPtr, PinnedWrapper};

/// Counts its drops.
struct Drops(Arc<AtomicUsize>);

impl Drop for Drops {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A host object with three unrelated interfaces; `beginEdit` answers its argument.
struct Host {
    _drops: Drops,
}

impl Class for Host {
    type Interfaces = (IHostApplication, IComponentHandler, IPlugFrame);
}

impl IHostApplicationTrait for Host {
    unsafe fn getName(&self, _name: *mut String128) -> tresult {
        kNotImplemented
    }
    unsafe fn createInstance(
        &self,
        _cid: *mut TUID,
        _iid: *mut TUID,
        _obj: *mut *mut c_void,
    ) -> tresult {
        kNotImplemented
    }
}

impl IComponentHandlerTrait for Host {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        id as tresult
    }
    unsafe fn performEdit(&self, _id: ParamID, _value: ParamValue) -> tresult {
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, _flags: int32) -> tresult {
        kResultOk
    }
}

impl IPlugFrameTrait for Host {
    unsafe fn resizeView(&self, _view: *mut IPlugView, _size: *mut ViewRect) -> tresult {
        kResultOk
    }
}

fn host() -> (PinnedWrapper<Host>, Arc<AtomicUsize>) {
    let drops = Arc::new(AtomicUsize::new(0));
    (
        PinnedWrapper::new(Host {
            _drops: Drops(drops.clone()),
        }),
        drops,
    )
}

fn vtbl(object: *mut FUnknown) -> FUnknownVtbl {
    // SAFETY: the caller passes a live object.
    unsafe { *(*object).vtbl }
}

/// `queryInterface` through the object's own virtual table, as a plugin calls it.
unsafe fn query_raw(object: *mut FUnknown, iid: *const TUID, out: *mut *mut c_void) -> tresult {
    // SAFETY: the caller passes a live object.
    unsafe { ((*(*object).vtbl).queryInterface)(object, iid, out) }
}

#[test]
fn the_count_starts_at_the_owner_and_counts_pointers() {
    let (host, _) = host();
    assert_eq!(host.ref_count(), 1);
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    assert_eq!(host.ref_count(), 2);
    let object = app.as_ptr() as *mut FUnknown;
    // SAFETY: `object` is live; the references taken are released.
    unsafe {
        assert_eq!((vtbl(object).addRef)(object), 3);
        assert_eq!((vtbl(object).release)(object), 2);
    }
    let clone = app.clone();
    assert_eq!(host.ref_count(), 3);
    drop(clone);
    drop(app);
    assert_eq!(host.ref_count(), 1);
}

#[test]
fn over_release_stays_readable_and_does_not_free() {
    let (host, drops) = host();
    let handler = host.to_com_ptr::<IComponentHandler>().unwrap();
    let object = handler.as_ptr() as *mut FUnknown;
    assert_eq!(host.ref_count(), 2);

    // Ten releases for two references: the count saturates at zero.
    // SAFETY: `object` is live (the owner holds the allocation); a pinned `release` frees nothing.
    unsafe {
        assert_eq!((vtbl(object).release)(object), 1);
        assert_eq!((vtbl(object).release)(object), 0);
        for _ in 0..8 {
            assert_eq!((vtbl(object).release)(object), 0);
        }
    }
    assert_eq!(host.ref_count(), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 0);

    // The object is still callable, and a query still works and counts from zero.
    // SAFETY: `handler` points to the live allocation.
    assert_eq!(unsafe { handler.beginEdit(42) }, 42);
    let mut out: *mut c_void = ptr::null_mut();
    // SAFETY: `object` is live and `out` a place to write a pointer to.
    let result = unsafe { query_raw(object, &IHostApplication_iid, &mut out) };
    assert_eq!(result, kResultOk);
    assert_eq!(host.ref_count(), 1);
    // SAFETY: `object` is live.
    assert_eq!(unsafe { (vtbl(object).addRef)(object) }, 2);

    // Dropping the pointers the test still holds only decrements: the count is already
    // below what they own, and nothing is freed.
    drop(handler);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(host);
    assert_eq!(drops.load(Ordering::SeqCst), 1, "the owner frees, once");
}

#[test]
fn under_release_does_not_leak_the_owners_allocation() {
    let (host, drops) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    // A plugin that never releases what it took.
    let _kept = app.clone().into_raw();
    let _kept_too = app.into_raw();
    assert_eq!(host.ref_count(), 3);
    drop(host);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the owner frees whatever the count says"
    );
}

#[test]
fn the_owners_drop_frees_exactly_once() {
    let (host, drops) = host();
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    let handle: &Host = &host;
    assert_eq!(Arc::strong_count(&handle._drops.0), 2);
    drop(host);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(Arc::strong_count(&drops), 1);
}

#[test]
fn the_last_pointer_going_does_not_free() {
    let (host, drops) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let unknown = app.cast::<FUnknown>().unwrap();
    drop(app);
    drop(unknown);
    assert_eq!(host.ref_count(), 1);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
}

#[test]
fn every_interface_answers_and_funknown_has_one_identity() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let handler = host.to_com_ptr::<IComponentHandler>().unwrap();
    let frame = host.to_com_ptr::<IPlugFrame>().unwrap();
    let addresses = [
        app.as_ptr() as usize,
        handler.as_ptr() as usize,
        frame.as_ptr() as usize,
    ];
    assert_ne!(addresses[0], addresses[1]);
    assert_ne!(addresses[1], addresses[2]);

    let from_app = app.cast::<FUnknown>().unwrap();
    let from_handler = handler.cast::<FUnknown>().unwrap();
    let from_frame = frame.cast::<FUnknown>().unwrap();
    assert_eq!(from_app.as_ptr(), from_handler.as_ptr());
    assert_eq!(from_app.as_ptr(), from_frame.as_ptr());
    assert_eq!(from_app.as_ptr() as usize, addresses[0]);
    assert_eq!(
        app.cast::<IComponentHandler>().unwrap().as_ptr() as usize,
        addresses[1]
    );
    assert_eq!(
        handler.cast::<IPlugFrame>().unwrap().as_ptr() as usize,
        addresses[2]
    );
    assert_eq!(
        host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as usize,
        addresses[0]
    );
}

#[test]
fn a_failed_query_writes_null_and_answers_no_interface() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let object = app.as_ptr() as *mut FUnknown;
    let count = host.ref_count();

    let mut out = ptr::dangling_mut::<c_void>();
    // SAFETY: `object` is live and `out` a place to write a pointer to.
    let result = unsafe { query_raw(object, &IComponent_iid, &mut out) };
    assert_eq!(result, kNoInterface);
    assert!(out.is_null());
    assert_eq!(
        host.ref_count(),
        count,
        "a refused query takes no reference"
    );

    let mut out = ptr::dangling_mut::<c_void>();
    // SAFETY: as above; a null `iid` is the case under test.
    let result = unsafe { query_raw(object, ptr::null(), &mut out) };
    assert_eq!(result, kInvalidArgument);
    assert!(out.is_null());
    // SAFETY: as above; a null `obj` is the case under test.
    let result = unsafe { query_raw(object, &IComponent_iid, ptr::null_mut()) };
    assert_eq!(result, kInvalidArgument);
}

#[test]
fn a_successful_query_takes_a_reference() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let object = app.as_ptr() as *mut FUnknown;
    let count = host.ref_count();
    let mut out: *mut c_void = ptr::null_mut();
    // SAFETY: `object` is live and `out` a place to write a pointer to.
    let result = unsafe { query_raw(object, &IHostApplication_iid, &mut out) };
    assert_eq!(result, kResultOk);
    assert_eq!(out as usize, object as usize);
    assert_eq!(host.ref_count(), count + 1);
    // SAFETY: the query gave us a reference, which we release.
    unsafe { ComPtr::<IHostApplication>::from_raw(out as *mut IHostApplication) };
    assert_eq!(host.ref_count(), count);
}

#[test]
fn a_wrapper_is_send_and_sync_when_its_class_is() {
    fn is_send_sync<T: Send + Sync>() {}
    is_send_sync::<PinnedWrapper<Host>>();
}

#[test]
fn concurrent_add_ref_and_release_balance_and_free_nothing() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 20_000;
    let (host, drops) = host();
    let address = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as usize;

    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(move || {
                let object = address as *mut FUnknown;
                for _ in 0..ROUNDS {
                    // SAFETY: the owner outlives the scope; each release pairs an addRef.
                    unsafe {
                        (vtbl(object).addRef)(object);
                        (vtbl(object).release)(object);
                    }
                }
            });
        }
    });
    assert_eq!(host.ref_count(), 1);

    // Threads that only over-release: the count ends at zero and nothing is freed.
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(move || {
                let object = address as *mut FUnknown;
                for _ in 0..ROUNDS {
                    // SAFETY: the owner outlives the scope; a pinned `release` frees nothing.
                    unsafe { (vtbl(object).release)(object) };
                }
            });
        }
    });
    assert_eq!(host.ref_count(), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(host);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn a_lent_object_the_plugin_only_calls_stays_untouched() {
    let (host, _) = host();
    let handler = host.as_com_ref::<IComponentHandler>().unwrap();
    // SAFETY: `handler` points to the live allocation.
    assert_eq!(unsafe { handler.beginEdit(7) }, 7);
    let mut out = ptr::dangling_mut::<c_void>();
    let object = handler.as_ptr() as *mut FUnknown;
    // SAFETY: `object` is live; a refused query takes no reference.
    let result = unsafe { query_raw(object, &IComponent_iid, &mut out) };
    assert_eq!(result, kNoInterface);
    assert!(!host.count_touched());
    assert_eq!(host.ref_count(), 1);
}

#[test]
fn a_stray_release_that_cancels_a_real_reference_still_reads_touched() {
    // One part of a plugin keeps a reference; another releases one it never took. The count
    // reads as the owner's alone, which is the case the flag exists for.
    let (host, _) = host();
    let object = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;
    // SAFETY: `object` is live; a pinned `release` frees nothing.
    unsafe {
        (vtbl(object).addRef)(object);
        (vtbl(object).release)(object);
    }
    assert_eq!(host.ref_count(), 1);
    assert!(host.count_touched());
}

#[test]
fn a_successful_query_touches_the_count() {
    let (host, _) = host();
    let object = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;
    let mut out: *mut c_void = ptr::null_mut();
    // SAFETY: `object` is live and `out` a place to write a pointer to.
    let result = unsafe { query_raw(object, &IHostApplication_iid, &mut out) };
    assert_eq!(result, kResultOk);
    assert!(host.count_touched());
}

#[test]
fn a_release_past_zero_touches_the_count() {
    let (host, _) = host();
    let object = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;
    // SAFETY: `object` is live; a pinned `release` frees nothing. Two releases for the owner's
    // one count: the second is past zero.
    unsafe {
        assert_eq!((vtbl(object).release)(object), 0);
        assert!(
            !host.count_touched(),
            "a release that the count covers is not past zero"
        );
        assert_eq!((vtbl(object).release)(object), 0);
    }
    assert!(host.count_touched());
}
