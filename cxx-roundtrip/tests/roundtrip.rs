//! The generated vtables against the C++ compiler's layout of Steinberg's headers.
//!
//! `cxx/harness.cpp` is compiled by the platform's C++ compiler (MSVC on Windows) against the
//! same headers the bindings come from. One test calls C++ objects through the generated vtables;
//! the other has C++ call a Rust host object through the headers' virtual calls.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;
use std::sync::Mutex;

use tutti_vst3_sys::Steinberg::Vst::BusDirections_::{kInput, kOutput};
use tutti_vst3_sys::Steinberg::Vst::BusInfo_::BusFlags_::kDefaultActive;
use tutti_vst3_sys::Steinberg::Vst::BusTypes_::{kAux, kMain};
use tutti_vst3_sys::Steinberg::Vst::MediaTypes_::kAudio;
use tutti_vst3_sys::Steinberg::Vst::{
    BusInfo, IComponent, IComponentHandler, IComponentHandlerTrait, IComponentTrait,
    IHostApplication, IHostApplicationTrait, IMidiLearn2, IMidiLearn2Trait, Midi2Controller,
    ParamID, ParamValue, String128,
};
use tutti_vst3_sys::Steinberg::{
    FUnknown, IPlugFrame, IPlugFrameTrait, IPlugView, IPluginBase, IPluginBaseTrait, TUID,
    ViewRect, int32, kInvalidArgument, kResultOk, tresult,
};
use tutti_vst3_sys::{Class, ComPtr, ComWrapper, PinnedWrapper};

unsafe extern "C" {
    fn cxx_plugin_new() -> *mut IComponent;
    fn cxx_plugin_calls(component: *mut IComponent) -> *const c_char;
    fn cxx_plugin_refs(component: *mut IComponent) -> u32;
    fn cxx_call_host(host: *mut FUnknown, edits: *mut c_int) -> c_int;
    fn cxx_overrelease_host(host: *mut FUnknown) -> c_int;
}

/// The calls the C++ object has logged so far.
fn calls(component: &ComPtr<IComponent>) -> String {
    // SAFETY: `component` is a live object of the harness, whose log is a NUL-terminated string
    // valid until the next call on the object.
    unsafe { CStr::from_ptr(cxx_plugin_calls(component.as_ptr())) }
        .to_str()
        .unwrap()
        .to_string()
}

fn refs(component: &ComPtr<IComponent>) -> u32 {
    // SAFETY: `component` is a live object of the harness.
    unsafe { cxx_plugin_refs(component.as_ptr()) }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn name_of(name: &String128) -> Vec<u16> {
    name.iter().copied().take_while(|&c| c != 0).collect()
}

#[test]
fn a_cxx_object_is_called_through_the_generated_vtables() {
    // SAFETY: the harness returns an object with one reference, which `ComPtr` owns.
    let component = unsafe { ComPtr::from_raw(cxx_plugin_new()).unwrap() };

    // The base interface's methods, reached through the derived interface's vtable chain.
    let base = component.cast::<IPluginBase>().unwrap();
    assert_eq!(base.as_ptr() as usize, component.as_ptr() as usize);
    // SAFETY: `base` and `component` are live objects of these interfaces; the pointers passed
    // are valid for the calls.
    unsafe {
        assert_eq!(base.initialize(ptr::null_mut()), kResultOk);

        let mut class_id: TUID = [0; 16];
        assert_eq!(component.getControllerClassId(&mut class_id), kResultOk);
        let expected: Vec<u8> = (0..16).map(|i| 0xA0 + i).collect();
        assert_eq!(class_id.map(|c| c.to_ne_bytes()[0]).to_vec(), expected);

        assert_eq!(component.setIoMode(0), kResultOk);
        assert_eq!(component.getBusCount(kAudio as _, kInput as _), 2);
        assert_eq!(component.getBusCount(kAudio as _, kOutput as _), 1);
        assert_eq!(component.getBusCount(1, kInput as _), 0);

        // An out-parameter struct with a `char16` name, an enum and flags.
        let mut info: BusInfo = std::mem::zeroed();
        assert_eq!(
            component.getBusInfo(kAudio as _, kInput as _, 1, &mut info),
            kResultOk
        );
        assert_eq!(info.mediaType, kAudio as _);
        assert_eq!(info.direction, kInput as _);
        assert_eq!(info.channelCount, 6);
        assert_eq!(name_of(&info.name), utf16("Main \u{e9}\u{4e2d}"));
        assert_eq!(info.busType, kAux as _);
        // `BusFlags` is `c_uint` on unix and `c_int` on Windows.
        #[allow(clippy::unnecessary_cast)]
        let default_active = kDefaultActive as u32;
        assert_eq!(info.flags, default_active);
        assert_eq!(
            component.getBusInfo(kAudio as _, kInput as _, 0, &mut info),
            kResultOk
        );
        assert_eq!(info.channelCount, 2);
        assert_eq!(info.busType, kMain as _);
        assert_eq!(
            component.getBusInfo(kAudio as _, kInput as _, 2, &mut info),
            kInvalidArgument
        );

        assert_eq!(
            component.activateBus(kAudio as _, kOutput as _, 0, 1),
            kResultOk
        );
        assert_eq!(component.setActive(1), kResultOk);
        assert_eq!(base.terminate(), kResultOk);
    }
    drop(base);

    assert_eq!(
        calls(&component),
        "queryInterface;initialize(null);getControllerClassId;setIoMode(0);\
         getBusCount(0,0);getBusCount(0,1);getBusCount(1,0);\
         getBusInfo(0,0,1);getBusInfo(0,0,0);getBusInfo(0,0,2);\
         activateBus(0,1,0,1);setActive(1);terminate;"
    );
}

#[test]
fn a_second_interface_and_a_struct_by_value() {
    // SAFETY: the harness returns an object with one reference, which `ComPtr` owns.
    let component = unsafe { ComPtr::from_raw(cxx_plugin_new()).unwrap() };
    assert_eq!(refs(&component), 1);

    // `IMidiLearn2` is the object's second base: another pointer into the same object.
    let learn = component.cast::<IMidiLearn2>().unwrap();
    assert_ne!(learn.as_ptr() as usize, component.as_ptr() as usize);
    assert_eq!(refs(&component), 2);
    // `FUnknown` asked of the second interface is the first interface's pointer.
    let unknown = learn.cast::<FUnknown>().unwrap();
    assert_eq!(unknown.as_ptr() as usize, component.as_ptr() as usize);
    assert_eq!(refs(&component), 3);
    drop(unknown);

    // A bit-field struct passed by value, and a plain scalar after it.
    let mut controller: Midi2Controller = Midi2Controller { __bits0: [0; 2] };
    controller.set_bank(100);
    controller.set_registered(1);
    controller.set_index(77);
    // SAFETY: `learn` is a live `IMidiLearn2`.
    unsafe {
        assert_eq!(
            learn.onLiveMidi2ControllerInput(3, 9, controller),
            kResultOk
        );
        assert_eq!(learn.onLiveMidi1ControllerInput(4, 10, 74), kResultOk);
    }
    assert_eq!(
        calls(&component),
        "queryInterface;queryInterface;midi2(3,9,100,1,77);midi1(4,10,74);"
    );

    drop(learn);
    assert_eq!(refs(&component), 1);
}

const NAME: &str = "Tutti\u{e9}\u{4e2d}";

/// A host with three unrelated interfaces, which the C++ side calls.
#[derive(Default)]
struct Host {
    events: Mutex<Vec<String>>,
}

impl Class for Host {
    type Interfaces = (IHostApplication, IComponentHandler, IPlugFrame);
}

impl IHostApplicationTrait for Host {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: the caller passes a `String128` to fill.
        let name = unsafe { &mut *name };
        let text = utf16(NAME);
        name[..text.len()].copy_from_slice(&text);
        name[text.len()] = 0;
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        _cid: *mut TUID,
        _iid: *mut TUID,
        _obj: *mut *mut c_void,
    ) -> tresult {
        kInvalidArgument
    }
}

impl IComponentHandlerTrait for Host {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.events.lock().unwrap().push(format!("begin({id})"));
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.events
            .lock()
            .unwrap()
            .push(format!("perform({id},{value})"));
        kResultOk
    }
    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.events.lock().unwrap().push(format!("end({id})"));
        4242
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.events
            .lock()
            .unwrap()
            .push(format!("restart({flags:#x})"));
        kResultOk
    }
}

impl IPlugFrameTrait for Host {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the caller passes a live `ViewRect`.
        let size = unsafe { *size };
        self.events.lock().unwrap().push(format!(
            "resize({},{},{},{},{})",
            view.is_null(),
            size.left,
            size.top,
            size.right,
            size.bottom
        ));
        kResultOk
    }
}

#[test]
fn cxx_calls_a_rust_host_object_through_virtual_calls() {
    let host = ComWrapper::new(Host::default());
    let unknown = host.to_com_ptr::<FUnknown>().unwrap();
    let count = host.ref_count();

    let mut edits: c_int = 0;
    // SAFETY: `unknown` is a live object; `edits` is a place to write an int.
    let failed = unsafe { cxx_call_host(unknown.as_ptr(), &mut edits) };
    assert_eq!(failed, 0, "the C++ check with this number failed");
    assert_eq!(edits, 3);

    assert_eq!(
        *host.events.lock().unwrap(),
        [
            "begin(7)",
            "perform(7,0.25)",
            "end(7)",
            "restart(0x55)",
            "resize(true,1,2,3,4)"
        ]
    );
    // Every reference the C++ side took, it released.
    assert_eq!(host.ref_count(), count);
}

#[test]
fn cxx_over_releasing_a_pinned_host_object_neither_frees_nor_breaks_it() {
    let host = PinnedWrapper::new(Host::default());
    let unknown = host.as_com_ref::<FUnknown>().unwrap();

    // SAFETY: the object is live until `host` drops, after the call.
    let failed = unsafe { cxx_overrelease_host(unknown.as_ptr()) };
    assert_eq!(failed, 0, "the C++ check with this number failed");

    // The C++ side released fifty-two references for the two it took: the count sits at zero,
    // and the object still answers.
    assert_eq!(host.ref_count(), 0);
    assert_eq!(*host.events.lock().unwrap(), ["begin(9)", "end(9)"]);
    let app = host.to_com_ptr::<IHostApplication>().unwrap();
    assert_eq!(host.ref_count(), 1);
    drop(app);
}
