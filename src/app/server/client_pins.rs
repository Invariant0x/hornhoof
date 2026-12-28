//! The list of the provider clients, for a slice that names one in its `pins`.
use std::fs;

const KIT: &str = "../../../stack/kit/clients.json";

/// The whole list as a constant of the slice that names pins: it fetches a client the image does not hold.
pub(super) fn list() -> String {
    println!("cargo:rerun-if-changed={KIT}");
    let list = fs::read_to_string(KIT).expect(KIT);
    format!("#[allow(dead_code)] const CLIENT_LIST: &str = {list:?};")
}
