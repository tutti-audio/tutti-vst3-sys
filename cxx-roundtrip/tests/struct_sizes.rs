//! The size and alignment of every struct Steinberg's `vststructsizecheck.h` checks, as the
//! platform's C++ compiler gives them, against the bindings' `size_of` and `align_of`.
//!
//! The harness includes `vststructsizecheck.h` and `typesizecheck.h`, so the SDK's own
//! `static_assert`s (one figure per platform) are compiled with it; this test is the other
//! direction: the Rust layout of the same structs equals what that compiler reports, on every OS
//! the round trip runs on (MSVC on Windows).

use std::ffi::{CStr, c_char, c_int};
use std::mem::{align_of, size_of};

use tutti_vst3_sys::Steinberg::Vst::{
    AudioBusBuffers, BusInfo, Chord, ChordEvent, DataEvent, Event, FrameRate, IContextMenuItem,
    KeyswitchInfo, LegacyMIDICCOutEvent, NoteExpressionTextEvent, NoteExpressionTypeInfo,
    NoteExpressionValueDescription, NoteExpressionValueEvent, NoteOffEvent, NoteOnEvent,
    ParameterInfo, PolyPressureEvent, ProcessContext, ProcessData, ProcessSetup, ProgramListInfo,
    RepresentationInfo, RoutingInfo, ScaleEvent, UnitInfo,
};
use tutti_vst3_sys::Steinberg::{PClassInfo, PClassInfo2, PClassInfoW, PFactoryInfo};

unsafe extern "C" {
    fn cxx_struct_count() -> c_int;
    fn cxx_struct_info(index: c_int, name: *mut *const c_char, size: *mut u64, align: *mut u64);
}

macro_rules! rust_structs {
    ($($ty:ident),* $(,)?) => {
        [$((stringify!($ty), size_of::<$ty>() as u64, align_of::<$ty>() as u64)),*]
    };
}

/// The structs of `vststructsizecheck.h`, in its order.
fn rust_structs() -> Vec<(&'static str, u64, u64)> {
    rust_structs![
        PFactoryInfo,
        PClassInfo,
        PClassInfo2,
        PClassInfoW,
        ProcessSetup,
        AudioBusBuffers,
        ProcessData,
        BusInfo,
        RoutingInfo,
        IContextMenuItem,
        ParameterInfo,
        NoteOnEvent,
        NoteOffEvent,
        DataEvent,
        PolyPressureEvent,
        ChordEvent,
        ScaleEvent,
        LegacyMIDICCOutEvent,
        Event,
        NoteExpressionValueDescription,
        NoteExpressionValueEvent,
        NoteExpressionTextEvent,
        NoteExpressionTypeInfo,
        KeyswitchInfo,
        FrameRate,
        Chord,
        ProcessContext,
        RepresentationInfo,
        UnitInfo,
        ProgramListInfo,
    ]
    .to_vec()
}

#[test]
fn every_struct_steinberg_checks_has_the_compilers_size_and_alignment() {
    // SAFETY: the harness returns a constant.
    let count = unsafe { cxx_struct_count() };
    let rust = rust_structs();
    assert_eq!(
        count as usize,
        rust.len(),
        "the harness and this test list a different number of structs"
    );
    for (index, (name, size, align)) in rust.into_iter().enumerate() {
        let mut cxx_name: *const c_char = std::ptr::null();
        let (mut cxx_size, mut cxx_align) = (0u64, 0u64);
        // SAFETY: `index` is below the count; the harness writes the three places, and the name
        // is a static NUL-terminated string.
        let cxx_name = unsafe {
            cxx_struct_info(index as c_int, &mut cxx_name, &mut cxx_size, &mut cxx_align);
            CStr::from_ptr(cxx_name).to_str().unwrap()
        };
        assert_eq!(cxx_name, name, "entry {index}");
        assert_eq!(size, cxx_size, "size_of {name}");
        assert_eq!(align, cxx_align, "align_of {name}");
    }
}
