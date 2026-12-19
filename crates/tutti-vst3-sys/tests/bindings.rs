//! The generated bindings against the headers: bit-fields, and interface ids.

// `c_char` is `u8` on some targets (aarch64 Linux) and `i8` on others.
#![allow(clippy::unnecessary_cast)]

use tutti_vst3_sys::Steinberg::Vst::{
    IAudioProcessor_iid, IComponent_iid, IEditController_iid, IHostApplication_iid,
    IMidiMapping2_iid, Midi2Controller, Midi2ControllerParamIDAssignment,
};
use tutti_vst3_sys::Steinberg::{FUnknown_iid, IPlugView_iid, TUID};
use tutti_vst3_sys::{Interface, Steinberg};

/// `struct Midi2Controller { uint8 bank : 7; TBool registered : 1; uint8 index : 7; TBool reserved : 1; }`
/// is two bytes in C++ (the bit-fields of one byte type share bytes): `bank` and `registered` in
/// the first, `index` and `reserved` in the second, each least significant bit first.
#[test]
fn midi2_controller_is_two_bytes() {
    assert_eq!(size_of::<Midi2Controller>(), 2);
    assert_eq!(align_of::<Midi2Controller>(), 1);
    assert_eq!(size_of::<Midi2ControllerParamIDAssignment>(), 12);
    assert_eq!(align_of::<Midi2ControllerParamIDAssignment>(), 4);
}

#[test]
fn midi2_controller_fields_land_on_the_bits_the_header_declares() {
    let mut controller = Midi2Controller { __bits0: [0; 2] };

    controller.set_bank(0x7F);
    assert_eq!(controller.__bits0, [0x7F, 0x00]);
    controller.set_bank(0);
    controller.set_registered(1);
    assert_eq!(controller.__bits0, [0x80, 0x00]);
    controller.set_registered(0);
    controller.set_index(0x7F);
    assert_eq!(controller.__bits0, [0x00, 0x7F]);
    controller.set_index(0);
    controller.set_reserved(1);
    assert_eq!(controller.__bits0, [0x00, 0x80]);
}

#[test]
fn midi2_controller_fields_round_trip_without_disturbing_each_other() {
    for bank in [0u8, 1, 0x40, 0x7F] {
        for registered in [0u8, 1] {
            for index in [0u8, 1, 0x2A, 0x7F] {
                for reserved in [0u8, 1] {
                    let mut controller = Midi2Controller { __bits0: [0xFF; 2] };
                    controller.set_bank(bank);
                    controller.set_registered(registered);
                    controller.set_index(index);
                    controller.set_reserved(reserved);
                    assert_eq!(controller.bank(), bank);
                    assert_eq!(controller.registered(), registered);
                    assert_eq!(controller.index(), index);
                    assert_eq!(controller.reserved(), reserved);
                }
            }
        }
    }
}

#[test]
fn a_bit_field_setter_drops_the_bits_above_its_width() {
    let mut controller = Midi2Controller { __bits0: [0; 2] };
    controller.set_bank(0xFF);
    assert_eq!(controller.bank(), 0x7F);
    assert_eq!(controller.registered(), 0);
    controller.set_registered(0xFE);
    assert_eq!(controller.registered(), 0);
    assert_eq!(controller.bank(), 0x7F);
}

/// The ids as the headers write them (`DECLARE_CLASS_IID`), as the canonical GUID string.
const IDS: [(&str, &TUID, &str); 7] = [
    (
        "FUnknown",
        &FUnknown_iid,
        "00000000-0000-0000-C000-000000000046",
    ),
    (
        "IComponent",
        &IComponent_iid,
        "E831FF31-F2D5-4301-928E-BBEE25697802",
    ),
    (
        "IAudioProcessor",
        &IAudioProcessor_iid,
        "42043F99-B7DA-453C-A569-E79D9AAEC33D",
    ),
    (
        "IEditController",
        &IEditController_iid,
        "DCD7BBE3-7742-448D-A874-AACC979C759E",
    ),
    (
        "IPlugView",
        &IPlugView_iid,
        "5BC32507-D060-49EA-A615-1B522B755B29",
    ),
    (
        "IMidiMapping2",
        &IMidiMapping2_iid,
        "6DE14B88-03F9-4F09-A255-2F0F9326593E",
    ),
    (
        "IHostApplication",
        &IHostApplication_iid,
        "58E595CC-DB2D-4969-8B6A-AF8C36A664E5",
    ),
];

/// The 16 bytes a `TUID` holds for a GUID string: the GUID's bytes in order everywhere but on
/// Windows, where the first three fields are little-endian, as a COM `GUID` is in memory.
fn tuid_bytes(guid: &str) -> [u8; 16] {
    let hex: Vec<u8> = guid.bytes().filter(|b| *b != b'-').collect();
    assert_eq!(hex.len(), 32);
    let mut bytes = [0u8; 16];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(std::str::from_utf8(&hex[2 * i..2 * i + 2]).unwrap(), 16).unwrap();
    }
    if cfg!(target_os = "windows") {
        bytes[0..4].reverse();
        bytes[4..6].reverse();
        bytes[6..8].reverse();
    }
    bytes
}

#[test]
fn interface_ids_are_the_headers_values() {
    for (name, iid, guid) in IDS {
        let bytes: Vec<u8> = iid.iter().map(|b| *b as u8).collect();
        assert_eq!(bytes, tuid_bytes(guid), "{name}_iid");
    }
}

#[test]
fn the_interface_trait_has_the_same_id() {
    let ids: [(&str, [u8; 16], &TUID); 3] = [
        (
            "IComponent",
            Steinberg::Vst::IComponent::IID,
            &IComponent_iid,
        ),
        ("IPlugView", Steinberg::IPlugView::IID, &IPlugView_iid),
        ("FUnknown", Steinberg::FUnknown::IID, &FUnknown_iid),
    ];
    for (name, guid, tuid) in ids {
        let bytes: Vec<u8> = tuid.iter().map(|b| *b as u8).collect();
        assert_eq!(guid.to_vec(), bytes, "{name}");
    }
}
