//! The phones the tests find: what the registry keeps for them (hardware keys worked out here independently of the code),
//! the picture of their screen, and the phone found on this computer or on a machine of the project. Every serial is made up.
use super::registry::Found;
use sha2::{Digest, Sha256};

/// What the registry keeps for the second physical phone (the Wi-Fi one), worked out here independently of the code.
pub(super) fn key_of_second() -> String {
    format!("{:x}", Sha256::digest("android:maker:PHONEBBB2"))
}
/// What the registry keeps for the first physical phone, worked out here independently of the code.
pub(super) fn key_of_first() -> String {
    format!("{:x}", Sha256::digest("android:brand:PHONEAAA1"))
}

/// The smallest PNG the slice accepts, of a screen of 810 x 1734 (the logical size of the phone of the tests).
pub(super) fn screen_png() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    out.extend(810_u32.to_be_bytes());
    out.extend(1734_u32.to_be_bytes());
    out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out.extend(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
    out
}
pub(super) fn found_first(serial: &str) -> Found {
    Found {
        machine: None,
        serial: serial.into(),
        hardware_key: key_of_first(),
    }
}
/// The first physical phone plugged into a machine of the project (F69) rather than into this computer.
pub(super) fn found_on(machine: &str, serial: &str) -> Found {
    Found {
        machine: Some(machine.into()),
        ..found_first(serial)
    }
}
/// The second physical phone, plugged into this computer.
pub(super) fn found_second_here(serial: &str) -> Found {
    Found {
        machine: None,
        ..found_second("unused", serial)
    }
}
/// The second physical phone, on a machine of the project.
pub(super) fn found_second(machine: &str, serial: &str) -> Found {
    Found {
        machine: Some(machine.into()),
        serial: serial.into(),
        hardware_key: format!("{:x}", Sha256::digest("android:maker:PHONEBBB2")),
    }
}
