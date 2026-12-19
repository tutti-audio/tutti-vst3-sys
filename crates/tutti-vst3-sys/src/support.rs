// Adapted from the `vst3` 0.3.0 crate (https://github.com/coupler-rs/vst3-rs), Copyright (c)
// Micah Johnston, MIT OR Apache-2.0; see NOTICE. Changes: the id byte orders are plain
// functions both compiled on every target, a failed `queryInterface` writes null, edition 2024
// `unsafe` blocks.

//! What the generated bindings call by hand-written name: interface id construction, and the
//! `FUnknown` glue of [`Unknown`](crate::Unknown) and of host objects.

use std::ffi::{c_char, c_void};
use std::ptr;

use crate::Steinberg::{
    FUnknown, FUnknownVtbl, TUID, kInvalidArgument, kNoInterface, kResultOk, tresult, uint32,
};
use crate::com::{Class, Construct, Guid, Header, InterfaceList, Wrapper};

/// The bytes of a `TUID` as `a`, `b`, `c` and `d` (the four 32-bit words of
/// `DECLARE_CLASS_IID (Interface, a, b, c, d)`) in the order every platform but Windows uses:
/// each word big-endian.
pub(crate) const fn uid_plain(a: u32, b: u32, c: u32, d: u32) -> TUID {
    let a = a.to_be_bytes();
    let b = b.to_be_bytes();
    let c = c.to_be_bytes();
    let d = d.to_be_bytes();
    [
        a[0] as c_char,
        a[1] as c_char,
        a[2] as c_char,
        a[3] as c_char,
        b[0] as c_char,
        b[1] as c_char,
        b[2] as c_char,
        b[3] as c_char,
        c[0] as c_char,
        c[1] as c_char,
        c[2] as c_char,
        c[3] as c_char,
        d[0] as c_char,
        d[1] as c_char,
        d[2] as c_char,
        d[3] as c_char,
    ]
}

/// The bytes of a `TUID` as `a`, `b`, `c` and `d` in Windows' order (`COM_COMPATIBLE`): the
/// memory layout of a `GUID` whose `Data1` is `a`, `Data2` the high half of `b`, `Data3` the low
/// half of `b`, and `Data4` the bytes of `c` and `d`.
pub(crate) const fn uid_com(a: u32, b: u32, c: u32, d: u32) -> TUID {
    let a = a.to_le_bytes();
    let b_high = ((b >> 16) as u16).to_le_bytes();
    let b_low = (b as u16).to_le_bytes();
    let c = c.to_be_bytes();
    let d = d.to_be_bytes();
    [
        a[0] as c_char,
        a[1] as c_char,
        a[2] as c_char,
        a[3] as c_char,
        b_high[0] as c_char,
        b_high[1] as c_char,
        b_low[0] as c_char,
        b_low[1] as c_char,
        c[0] as c_char,
        c[1] as c_char,
        c[2] as c_char,
        c[3] as c_char,
        d[0] as c_char,
        d[1] as c_char,
        d[2] as c_char,
        d[3] as c_char,
    ]
}

/// Constructs a 16-byte [`TUID`] from four 32-bit integers: the arguments of the SDK's
/// `INLINE_UID` and `DECLARE_CLASS_IID`.
///
/// The byte order of the result differs between Windows and the other platforms, as the SDK's
/// does: on Windows the bytes are those of a COM `GUID`, elsewhere each integer is big-endian.
pub const fn uid(a: u32, b: u32, c: u32, d: u32) -> TUID {
    if cfg!(target_os = "windows") {
        uid_com(a, b, c, d)
    } else {
        uid_plain(a, b, c, d)
    }
}

/// A `TUID` as the [`Guid`] of the COM support types.
// `c_char` is `u8` on some targets (aarch64 Linux) and `i8` on others: the cast is not always a no-op.
#[allow(clippy::unnecessary_cast)]
pub(crate) const fn tuid_as_guid(tuid: TUID) -> Guid {
    let mut guid = [0; 16];
    let mut i = 0;
    while i < 16 {
        guid[i] = tuid[i] as u8;
        i += 1;
    }
    guid
}

/// `FUnknown::queryInterface` through an object's virtual table: the interface pointer, owned,
/// if the object has the interface.
///
/// # Safety
///
/// `this` must point to a live object of an interface that derives from `FUnknown`.
#[inline]
pub(crate) unsafe fn FUnknown_query_interface(
    this: *mut c_void,
    iid: &Guid,
) -> Option<*mut c_void> {
    let ptr = this as *mut FUnknown;
    let mut obj = ptr::null_mut();
    // SAFETY: the caller guarantees `this` is a live `FUnknown`, whose vtable is valid.
    let result =
        unsafe { ((*(*ptr).vtbl).queryInterface)(ptr, iid.as_ptr() as *const TUID, &mut obj) };

    if result == kResultOk && !obj.is_null() {
        Some(obj)
    } else {
        None
    }
}

/// `FUnknown::addRef` through an object's virtual table.
///
/// # Safety
///
/// `this` must point to a live object of an interface that derives from `FUnknown`.
#[inline]
pub(crate) unsafe fn FUnknown_add_ref(this: *mut c_void) -> usize {
    let ptr = this as *mut FUnknown;
    // SAFETY: the caller guarantees `this` is a live `FUnknown`, whose vtable is valid.
    unsafe { ((*(*ptr).vtbl).addRef)(ptr) as usize }
}

/// `FUnknown::release` through an object's virtual table.
///
/// # Safety
///
/// `this` must point to a live object of an interface that derives from `FUnknown`, of which the
/// caller owns one reference.
#[inline]
pub(crate) unsafe fn FUnknown_release(this: *mut c_void) -> usize {
    let ptr = this as *mut FUnknown;
    // SAFETY: the caller guarantees `this` is a live `FUnknown`, whose vtable is valid.
    unsafe { ((*(*ptr).vtbl).release)(ptr) as usize }
}

impl FUnknown {
    /// The virtual table of `FUnknown` for the class `C`, in a header at `OFFSET`.
    pub(crate) const fn make_vtbl<C, W, const OFFSET: isize>() -> FUnknownVtbl
    where
        C: Class,
        W: Wrapper<C>,
    {
        unsafe extern "system" fn queryInterface<C, W, const OFFSET: isize>(
            this: *mut FUnknown,
            iid: *const TUID,
            obj: *mut *mut c_void,
        ) -> tresult
        where
            C: Class,
            W: Wrapper<C>,
        {
            if obj.is_null() {
                return kInvalidArgument;
            }
            // SAFETY: `obj` is non-null; the caller passes a place to write a pointer to.
            unsafe { obj.write_unaligned(ptr::null_mut()) };
            if iid.is_null() {
                return kInvalidArgument;
            }

            // SAFETY: `this` is the interface object at `OFFSET` of a live header, and `iid`
            // points to 16 bytes, which have the alignment of a `Guid`.
            unsafe {
                let header_ptr = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
                match C::Interfaces::query(&*(iid as *const Guid)) {
                    Some(offset) => {
                        let ptr = W::data_from_header(header_ptr);
                        W::add_ref(ptr);

                        obj.write_unaligned((header_ptr as *mut u8).offset(offset) as *mut c_void);

                        kResultOk
                    }
                    None => kNoInterface,
                }
            }
        }

        unsafe extern "system" fn addRef<C, W, const OFFSET: isize>(this: *mut FUnknown) -> uint32
        where
            C: Class,
            W: Wrapper<C>,
        {
            // SAFETY: `this` is the interface object at `OFFSET` of a live header.
            unsafe {
                let header_ptr = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
                let ptr = W::data_from_header(header_ptr);
                W::add_ref(ptr) as uint32
            }
        }

        unsafe extern "system" fn release<C, W, const OFFSET: isize>(this: *mut FUnknown) -> uint32
        where
            C: Class,
            W: Wrapper<C>,
        {
            // SAFETY: `this` is the interface object at `OFFSET` of a live header, of which the
            // caller owns a reference.
            unsafe {
                let header_ptr = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
                let ptr = W::data_from_header(header_ptr);
                W::release(ptr) as uint32
            }
        }

        FUnknownVtbl {
            queryInterface: queryInterface::<C, W, OFFSET>,
            addRef: addRef::<C, W, OFFSET>,
            release: release::<C, W, OFFSET>,
        }
    }
}

// SAFETY: `OBJ` is an `FUnknown` whose vtable pointer is a valid, static `FUnknownVtbl`.
unsafe impl<C, W, const OFFSET: isize> Construct<C, W, OFFSET> for FUnknown
where
    C: Class,
    W: Wrapper<C>,
{
    const OBJ: FUnknown = FUnknown {
        vtbl: &Self::make_vtbl::<C, W, OFFSET>(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    // `DECLARE_CLASS_IID (IComponent, 0xE831FF31, 0xF2D54301, 0x928EBBEE, 0x25697802)`, the GUID
    // {E831FF31-F2D5-4301-928E-BBEE25697802}.
    const WORDS: (u32, u32, u32, u32) = (0xE831FF31, 0xF2D54301, 0x928EBBEE, 0x25697802);

    // `c_char` is `u8` on some targets and `i8` on others.
    #[allow(clippy::unnecessary_cast)]
    fn bytes(tuid: TUID) -> [u8; 16] {
        tuid.map(|b| b as u8)
    }

    #[test]
    fn the_plain_order_is_each_word_big_endian() {
        let (a, b, c, d) = WORDS;
        assert_eq!(
            bytes(uid_plain(a, b, c, d)),
            [
                0xE8, 0x31, 0xFF, 0x31, 0xF2, 0xD5, 0x43, 0x01, 0x92, 0x8E, 0xBB, 0xEE, 0x25, 0x69,
                0x78, 0x02
            ]
        );
    }

    #[test]
    fn the_com_order_is_the_memory_layout_of_a_guid() {
        let (a, b, c, d) = WORDS;
        assert_eq!(
            bytes(uid_com(a, b, c, d)),
            [
                0x31, 0xFF, 0x31, 0xE8, 0xD5, 0xF2, 0x01, 0x43, 0x92, 0x8E, 0xBB, 0xEE, 0x25, 0x69,
                0x78, 0x02
            ]
        );
    }

    #[test]
    fn uid_is_the_order_of_the_target() {
        let (a, b, c, d) = WORDS;
        let expected = if cfg!(target_os = "windows") {
            uid_com(a, b, c, d)
        } else {
            uid_plain(a, b, c, d)
        };
        assert_eq!(uid(a, b, c, d), expected);
    }
}
