//! Host objects built with `Class` and `ComWrapper`: what a plugin sees of them.

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tutti_vst3_sys::Steinberg::Vst::{
    BusDirection, BusInfo, IComponent, IComponent_iid, IComponentHandler, IComponentHandlerTrait,
    IComponentTrait, IHostApplication, IHostApplication_iid, IHostApplicationTrait, IoMode,
    MediaType, ParamID, ParamValue, RoutingInfo, String128,
};
use tutti_vst3_sys::Steinberg::{
    FUnknown, FUnknownVtbl, IBStream, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugView_iid,
    IPluginBase, IPluginBaseTrait, TBool, TUID, ViewRect, int32, kInvalidArgument, kNoInterface,
    kNotImplemented, kResultOk, tresult,
};
use tutti_vst3_sys::{Class, ComPtr, ComWrapper};

/// Counts its drops.
struct Drops(Arc<AtomicUsize>);

impl Drop for Drops {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A host object with three unrelated interfaces.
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

/// A class of one interface that derives from another: `IComponent` is an `IPluginBase`.
struct Component {
    _drops: Drops,
}

impl Class for Component {
    type Interfaces = (IComponent,);
}

impl IPluginBaseTrait for Component {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for Component {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        kNotImplemented
    }
    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, _type: MediaType, _dir: BusDirection) -> int32 {
        0
    }
    unsafe fn getBusInfo(
        &self,
        _type: MediaType,
        _dir: BusDirection,
        _index: int32,
        _bus: *mut BusInfo,
    ) -> tresult {
        kInvalidArgument
    }
    unsafe fn getRoutingInfo(&self, _in: *mut RoutingInfo, _out: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(
        &self,
        _type: MediaType,
        _dir: BusDirection,
        _index: int32,
        _state: TBool,
    ) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
}

/// `queryInterface` through the object's own virtual table, as a plugin calls it.
unsafe fn query_raw(object: *mut FUnknown, iid: *const TUID, out: *mut *mut c_void) -> tresult {
    // SAFETY: the caller passes a live object.
    unsafe { ((*(*object).vtbl).queryInterface)(object, iid, out) }
}

fn vtbl(object: *mut FUnknown) -> FUnknownVtbl {
    // SAFETY: the caller passes a live object.
    unsafe { *(*object).vtbl }
}

fn host() -> (ComWrapper<Host>, Arc<AtomicUsize>) {
    let drops = Arc::new(AtomicUsize::new(0));
    (
        ComWrapper::new(Host {
            _drops: Drops(drops.clone()),
        }),
        drops,
    )
}

#[test]
fn every_interface_answers_and_funknown_has_one_identity() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let handler = host.to_com_ptr::<IComponentHandler>().unwrap();
    let frame = host.to_com_ptr::<IPlugFrame>().unwrap();

    // The interfaces are distinct pointers into one object.
    let addresses = [
        app.as_ptr() as usize,
        handler.as_ptr() as usize,
        frame.as_ptr() as usize,
    ];
    assert_ne!(addresses[0], addresses[1]);
    assert_ne!(addresses[1], addresses[2]);

    // Asked through any interface, every interface of the object answers, and `FUnknown`
    // answers with the same pointer: the first interface's.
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
        frame.cast::<IHostApplication>().unwrap().as_ptr() as usize,
        addresses[0]
    );
}

#[test]
fn a_derived_interface_answers_for_its_base() {
    let drops = Arc::new(AtomicUsize::new(0));
    let component = ComWrapper::new(Component {
        _drops: Drops(drops),
    });
    let ptr = component.to_com_ptr::<IComponent>().unwrap();

    let base = ptr.cast::<IPluginBase>().unwrap();
    assert_eq!(base.as_ptr() as usize, ptr.as_ptr() as usize);
    let unknown = ptr.cast::<FUnknown>().unwrap();
    assert_eq!(unknown.as_ptr() as usize, ptr.as_ptr() as usize);
    // The wrapper hands out the base too.
    assert_eq!(
        component.to_com_ptr::<IPluginBase>().unwrap().as_ptr() as usize,
        ptr.as_ptr() as usize
    );
}

#[test]
fn the_methods_reach_the_class() {
    let (host, _) = host();
    let handler = host.to_com_ptr::<IComponentHandler>().unwrap();
    // SAFETY: `handler` is a live `IComponentHandler`.
    assert_eq!(unsafe { handler.beginEdit(42) }, 42);
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    // SAFETY: `app` is a live `IHostApplication`.
    assert_eq!(unsafe { app.getName(ptr::null_mut()) }, kNotImplemented);
}

#[test]
fn a_failed_query_writes_null_and_answers_no_interface() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let object = app.as_ptr() as *mut FUnknown;
    let count = host.ref_count();

    // The object has no `IComponent` and no `IPlugView`.
    for iid in [&IComponent_iid, &IPlugView_iid] {
        let mut out = ptr::dangling_mut::<c_void>();
        // SAFETY: `object` is a live object and `out` a place to write a pointer to.
        let result = unsafe { query_raw(object, iid, &mut out) };
        assert_eq!(result, kNoInterface);
        assert!(out.is_null());
    }
    // A refused query takes no reference.
    assert_eq!(host.ref_count(), count);

    // A null `iid` or `obj` is refused, and `*obj` is still written when it exists.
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
fn a_successful_query_takes_a_reference_and_answers_ok() {
    let (host, _) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let object = app.as_ptr() as *mut FUnknown;
    let count = host.ref_count();

    let mut out: *mut c_void = ptr::null_mut();
    // SAFETY: `object` is a live object and `out` a place to write a pointer to.
    let result = unsafe { query_raw(object, &IHostApplication_iid, &mut out) };
    assert_eq!(result, kResultOk);
    assert_eq!(out as usize, object as usize);
    assert_eq!(host.ref_count(), count + 1);
    // SAFETY: the query gave us a reference, which we release.
    unsafe { ComPtr::<IHostApplication>::from_raw(out as *mut IHostApplication) };
    assert_eq!(host.ref_count(), count);
}

#[test]
fn the_reference_count_counts_wrapper_and_pointers() {
    let (host, _) = host();
    assert_eq!(host.ref_count(), 1);

    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    assert_eq!(host.ref_count(), 2);
    let object = app.as_ptr() as *mut FUnknown;
    // `addRef` and `release` answer the count after the change.
    // SAFETY: `object` is live and the references taken are released.
    unsafe {
        assert_eq!((vtbl(object).addRef)(object), 3);
        assert_eq!((vtbl(object).addRef)(object), 4);
        assert_eq!((vtbl(object).release)(object), 3);
        assert_eq!((vtbl(object).release)(object), 2);
    }
    let clone = app.clone();
    assert_eq!(host.ref_count(), 3);
    drop(clone);
    assert_eq!(host.ref_count(), 2);
    let other = host.clone();
    assert_eq!(host.ref_count(), 3);
    drop(other);
    drop(app);
    assert_eq!(host.ref_count(), 1);
}

#[test]
fn the_object_is_freed_when_the_last_reference_goes() {
    let (host, drops) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let handler = host.to_com_ptr::<IComponentHandler>().unwrap();
    let unknown = app.cast::<FUnknown>().unwrap();

    drop(host);
    assert_eq!(drops.load(Ordering::SeqCst), 0, "pointers keep it alive");
    drop(app);
    drop(handler);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        0,
        "the FUnknown pointer keeps it alive"
    );
    // SAFETY: the pointer is live and still usable after the wrapper went away.
    unsafe {
        let object = unknown.as_ptr();
        assert_eq!((vtbl(object).addRef)(object), 2);
        assert_eq!((vtbl(object).release)(object), 1);
    }
    drop(unknown);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "freed exactly once, at zero"
    );
}

#[test]
fn the_last_reference_may_be_released_on_another_thread() {
    struct Send_(usize);
    // SAFETY: the address is only turned back into the pointer on the thread that releases it.
    unsafe impl Send for Send_ {}

    let (host, drops) = host();
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    let address = Send_(app.into_raw() as usize);
    drop(host);
    assert_eq!(drops.load(Ordering::SeqCst), 0);

    std::thread::spawn(move || {
        let address = address;
        // SAFETY: the address is the reference `into_raw` gave up, released once here.
        let app =
            unsafe { ComPtr::<IHostApplication>::from_raw(address.0 as *mut IHostApplication) };
        drop(app);
    })
    .join()
    .unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

/// A `ComWrapper` of a `Send + Sync` class is, and only then.
#[test]
fn a_wrapper_is_send_and_sync_when_its_class_is() {
    fn is_send_sync<T: Send + Sync>() {}
    is_send_sync::<ComWrapper<Host>>();
}

/// A class with state that every one of its interfaces reaches.
#[derive(Default)]
struct Shared {
    value: AtomicUsize,
}

impl Class for Shared {
    type Interfaces = (IHostApplication, IComponentHandler, IPlugFrame);
}

impl IHostApplicationTrait for Shared {
    unsafe fn getName(&self, _name: *mut String128) -> tresult {
        self.value.load(Ordering::SeqCst) as tresult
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

impl IComponentHandlerTrait for Shared {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.value.store(id as usize, Ordering::SeqCst);
        kResultOk
    }
    unsafe fn performEdit(&self, _id: ParamID, _value: ParamValue) -> tresult {
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, _flags: int32) -> tresult {
        self.value.load(Ordering::SeqCst) as tresult
    }
}

impl IPlugFrameTrait for Shared {
    unsafe fn resizeView(&self, _view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the caller passes a live `ViewRect`.
        let right = unsafe { (*size).right };
        self.value.swap(right as usize, Ordering::SeqCst) as tresult
    }
}

/// Each interface's pointer is shifted by its header's place in the object: a call through the
/// second or third interface still reaches the one value of the class.
#[test]
fn the_state_of_the_class_is_read_through_a_non_first_interface() {
    let object = ComWrapper::new(Shared::default());
    let app = object.to_com_ptr::<IHostApplication>().unwrap();
    let handler = object.to_com_ptr::<IComponentHandler>().unwrap();
    let frame = object.to_com_ptr::<IPlugFrame>().unwrap();

    // SAFETY: each pointer is a live object of its interface; `rect` is valid for the call.
    unsafe {
        // Written through the second interface, read through the third's and the first's.
        assert_eq!(handler.beginEdit(77), kResultOk);
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 91,
            bottom: 0,
        };
        assert_eq!(frame.resizeView(ptr::null_mut(), &mut rect), 77);
        assert_eq!(app.getName(ptr::null_mut()), 91);
        assert_eq!(handler.restartComponent(0), 91);
    }
}

/// Reference counting and `queryInterface` from many threads at once leave the count where it
/// began, and the object alive until the last reference goes. No timing: each thread does a fixed
/// amount of work and the threads are joined.
#[test]
fn concurrent_add_ref_release_and_query_interface_balance() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 2_000;

    let drops = Arc::new(AtomicUsize::new(0));
    let object = ComWrapper::new(Host {
        _drops: Drops(drops.clone()),
    });
    let app = object.to_com_ptr::<IHostApplication>().unwrap();
    let count = object.ref_count();

    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                // The wrapper is `Sync`; the pointers are made on this thread.
                let app = object.to_com_ptr::<IHostApplication>().unwrap();
                let unknown = app.as_ptr() as *mut FUnknown;
                for _ in 0..ROUNDS {
                    // `queryInterface` takes a reference for the pointer it answers.
                    let handler = app.cast::<IComponentHandler>().unwrap();
                    let frame = handler.cast::<IPlugFrame>().unwrap();
                    assert!(app.cast::<IComponent>().is_none());
                    // SAFETY: `unknown` is live for the scope; each `addRef` is released.
                    unsafe {
                        (vtbl(unknown).addRef)(unknown);
                        (vtbl(unknown).release)(unknown);
                    }
                    let again = frame.clone();
                    drop(again);
                    drop(frame);
                    drop(handler);
                }
            });
        }
    });

    assert_eq!(object.ref_count(), count);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(app);
    drop(object);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
