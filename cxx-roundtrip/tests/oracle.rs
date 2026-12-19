//! The constants and enum types the C++ compiler gives the headers on this OS, against the
//! bindings' `cfg`-selected ones.

use std::ffi::c_int;

use tutti_vst3_sys::Steinberg::Vst::{
    BusDirections, BusTypes, ComponentFlags, IoModes, MediaTypes, ParameterInfo_::ParameterFlags,
    ProcessModes, RestartFlags,
};
use tutti_vst3_sys::Steinberg::{
    int32, kInternalError, kInvalidArgument, kNoInterface, kNotImplemented, kNotInitialized,
    kOutOfMemory, kResultFalse, kResultOk,
};

unsafe extern "C" {
    fn cxx_tresults(out: *mut int32);
    fn cxx_enums(out: *mut c_int);
}

#[test]
fn the_result_codes_are_the_compilers_on_this_os() {
    let mut cxx = [0 as int32; 8];
    // SAFETY: the harness writes eight values.
    unsafe { cxx_tresults(cxx.as_mut_ptr()) };
    assert_eq!(
        cxx,
        [
            kResultOk,
            kResultFalse,
            kNoInterface,
            kInvalidArgument,
            kNotImplemented,
            kInternalError,
            kNotInitialized,
            kOutOfMemory
        ]
    );
    // The headers write Windows' HRESULTs where `COM_COMPATIBLE` is set (Windows) and the plain
    // codes of `enum { kNoInterface = -1, kResultOk, ... }` elsewhere.
    let expected: [int32; 8] = if cfg!(windows) {
        [
            0,
            1,
            0x8000_4002_u32 as i32,
            0x8007_0057_u32 as i32,
            0x8000_4001_u32 as i32,
            0x8000_4005_u32 as i32,
            0x8000_FFFF_u32 as i32,
            0x8007_000E_u32 as i32,
        ]
    } else {
        [0, 1, -1, 2, 3, 4, 5, 6]
    };
    assert_eq!(cxx, expected);
}

/// The size and signedness of an integer type.
fn describe<T: Copy + TryFrom<i8>>() -> (c_int, c_int) {
    let size = size_of::<T>() as c_int;
    // A signed type holds -1.
    let signed = T::try_from(-1).is_ok() as c_int;
    (size, signed)
}

#[test]
fn the_enum_base_types_are_the_compilers_on_this_os() {
    let mut cxx = [0 as c_int; 16];
    // SAFETY: the harness writes eight pairs.
    unsafe { cxx_enums(cxx.as_mut_ptr()) };
    let rust = [
        ("MediaTypes", describe::<MediaTypes>()),
        ("BusDirections", describe::<BusDirections>()),
        ("BusTypes", describe::<BusTypes>()),
        ("IoModes", describe::<IoModes>()),
        ("ComponentFlags", describe::<ComponentFlags>()),
        ("ProcessModes", describe::<ProcessModes>()),
        ("RestartFlags", describe::<RestartFlags>()),
        ("ParameterFlags", describe::<ParameterFlags>()),
    ];
    for (i, (name, (size, signed))) in rust.into_iter().enumerate() {
        assert_eq!((cxx[2 * i], cxx[2 * i + 1]), (size, signed), "{name}");
    }
}
