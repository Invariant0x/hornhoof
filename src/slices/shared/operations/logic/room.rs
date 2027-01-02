//! The letter to the first officer when there is no room on the disk.

use super::Inbox;
use app_platform::{documents::officer_of, storage::StorageHeadroom};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// What `storage_shortfall` of the store says: the bytes asked for, what there is, and what waits for them.
pub(super) type Shortfall = (u64, StorageHeadroom, Option<String>);

/// Once of each thing that waits, and again when there was room between.
pub(super) fn tell(
    crew: &Value,
    told: &mut BTreeSet<String>,
    short: Option<Shortfall>,
    inbox: &Inbox,
) {
    let Some((requested, room, waits)) = short else {
        return told.clear();
    };
    let waits = waits.unwrap_or_default();
    let Some(officer) = officer_of(crew).filter(|_| !told.contains(&waits)) else {
        return;
    };
    let bytes = json!({
        "quota": room.quota_bytes, "project": room.data_used_bytes, "private": room.private_used_bytes,
        "available": room.available_bytes, "requested": requested,
    });
    let text = format!(
        "{waits}\nThere is no room on the disk after the automatic cleanup. Measured bytes: {bytes}. Deleting data and \
         changing the quota are the captain's decisions. Sizes of single Docker packages are not measured."
    );
    if inbox("send", json!({ "to": [officer], "text": text.trim_start() })).is_some() {
        told.insert(waits);
    }
}
