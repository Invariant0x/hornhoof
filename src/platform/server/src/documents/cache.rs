//! The parsed project kept in memory: one copy per project folder, shared by every reader. Each use
//! first takes the file's [`FileStamp`], so a file replaced from outside (a restored backup, an older
//! server in between) is read again, and an unchanged one is neither read nor parsed. The copy is the
//! whole record, private parts included: what an answer may hold is decided for each answer, as before.

use super::{Failure, PATH, Project, parse, unavailable};
use crate::storage::{FileStamp, Store, StoreError};
use std::{
    collections::BTreeMap,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

type Slot = Arc<Mutex<Option<(FileStamp, Arc<Project>)>>>;
static SLOTS: Mutex<BTreeMap<PathBuf, Slot>> = Mutex::new(BTreeMap::new());

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing is left half written under these locks: a slot holds a whole project or none.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn slot(store: &Store) -> Slot {
    hold(&SLOTS)
        .entry(store.data_dir().to_path_buf())
        .or_default()
        .clone()
}

/// The project as the file says it is now; `None` when there is no file. Readers that find it changed
/// wait for one of them to parse it, so there is one copy and not one for each.
pub(super) fn load(store: &Store) -> Result<Option<Arc<Project>>, Failure> {
    let slot = slot(store);
    let mut held = hold(&slot);
    let Some((mut file, len)) = store.open_file(PATH).map_err(|_| unavailable())? else {
        *held = None;
        return Ok(None);
    };
    let stamp = FileStamp::of(&file.metadata().map_err(|_| unavailable())?);
    if let Some((known, project)) = &*held
        && *known == stamp
    {
        return Ok(Some(project.clone()));
    }
    // Let the old copy go before the new one is built.
    *held = None;
    let mut data = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.read_to_end(&mut data).map_err(|_| unavailable())?;
    let project = Arc::new(parse(&data)?);
    *held = Some((stamp, project.clone()));
    Ok(Some(project))
}

/// Writes `project` and, only once it is in the file, keeps it. After a refused write the memory still
/// holds what the file holds. The caller holds the writers' lock of this module.
pub(super) fn save(store: &Store, project: Project) -> Result<(), StoreError> {
    let written = store.write_json_stamped(PATH, &project)?;
    *hold(&slot(store)) = written.map(|stamp| (stamp, Arc::new(project)));
    Ok(())
}

/// What is kept now, without looking at the file.
#[cfg(test)]
pub(super) fn kept(store: &Store) -> Option<Arc<Project>> {
    hold(&slot(store))
        .as_ref()
        .map(|(_, project)| project.clone())
}
