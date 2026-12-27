//! Persist only token digests. The current account record supplies identity and permissions.
use super::{HashMap, LIFETIME, Principal, Session, Sessions, SystemTime, Token};
use crate::storage::{Store, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PATH: &str = "state/browser-sessions.json";

#[derive(Serialize, Deserialize)]
struct Saved {
    token: Token,
    account: Token,
    /// The kind of the sign-in; a file written before it was kept holds outside ones only.
    #[serde(default = "outside")]
    external: bool,
    /// Empty for a local one: a version before this reads the file and matches the row to no sign-in.
    origin: String,
    expires: SystemTime,
}

fn outside() -> bool {
    true
}

/// The account with its rights and address; its name may change.
pub(super) fn account(user: &Principal) -> Token {
    Sha256::new()
        .chain_update(user.id.as_bytes())
        .chain_update([0, u8::from(user.owner)])
        .chain_update(user.email.as_bytes())
        .finalize()
        .into()
}

impl Sessions {
    pub fn persistent(store: Store) -> Self {
        let users = crate::catalog::get().session_users(&store);
        Self::of_accounts(store, users)
    }

    /// The accounts that cannot be read are not «nobody»: the sessions saved for them would be dropped. The server
    /// still starts, so that the owner can get in and repair; it keeps sessions in memory and leaves the saved ones.
    fn of_accounts(store: Store, users: Result<Vec<Principal>, StoreError>) -> Self {
        match users {
            Ok(users) => Self::restore(store, users),
            Err(error) => {
                eprintln!(
                    "The accounts cannot be read, saved sign-ins are left as they are: {error}"
                );
                Self::default()
            }
        }
    }

    fn restore(store: Store, users: Vec<Principal>) -> Self {
        let people: HashMap<_, _> = users.into_iter().map(|u| (account(&u), u)).collect();
        let now = SystemTime::now();
        let mut live = HashMap::new();
        for row in store
            .read_json::<Vec<Saved>>(PATH)
            .ok()
            .flatten()
            .unwrap_or_default()
        {
            if row.expires <= now || row.expires > now + LIFETIME || live.len() >= 1024 {
                continue;
            }
            if let Some(user) = people.get(&row.account) {
                live.insert(
                    row.token,
                    Session {
                        user: user.clone(),
                        external: row.external,
                        lease: Some(row.origin).filter(|_| row.external),
                        expiry: row.expires,
                        replaces: None,
                    },
                );
            }
        }
        Self {
            live: std::sync::Arc::new(std::sync::Mutex::new(live)),
            store: Some(store),
            ..Self::default()
        }
    }

    pub(super) fn save_sessions(&self, table: &HashMap<Token, Session>) -> bool {
        let Some(store) = &self.store else {
            return true;
        };
        let now = SystemTime::now();
        let rows: Vec<_> = table
            .iter()
            .filter_map(|(token, s)| {
                if s.expiry <= now || (s.external && s.lease.is_none()) {
                    return None;
                }
                Some(Saved {
                    token: *token,
                    account: account(&s.user),
                    external: s.external,
                    origin: s.lease.clone().unwrap_or_default(),
                    expires: s.expiry,
                })
            })
            .collect();
        store.write_json(PATH, &rows).is_ok()
    }

    /// Never reload a session that was signed out: a table that cannot be replaced goes, which a full disk allows.
    pub(super) fn drop_saved(&self) {
        if let Some(store) = &self.store
            && let Err(error) = store.remove_file(PATH)
        {
            eprintln!("The saved sign-ins stay, one that ended among them: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::disk_takes;
    use axum::http::{HeaderMap, header};

    #[test]
    fn restart_preserves_only_unexpired_sessions_of_unchanged_accounts_until_logout() {
        let root = std::env::temp_dir().join(format!("hh-session-{}", std::process::id()));
        let store = Store::new(root.clone(), 1024 * 1024);
        let person = Principal {
            id: "u".into(),
            name: "Mira".into(),
            email: "mira@example.test".into(),
            owner: false,
        };
        let open = || Sessions::restore(store.clone(), vec![person.clone()]);
        let sessions = open();
        let mut headers = HeaderMap::new();
        let cookie = (sessions.context(&headers, true).begin)(person.clone()).unwrap();
        let pair = cookie.split(';').next().unwrap();
        headers.insert(header::COOKIE, pair.parse().unwrap());
        let disk = std::fs::read_to_string(root.join(PATH)).unwrap();
        assert!(!disk.contains(pair.split_once('=').unwrap().1));
        assert!(!disk.contains(&person.email));
        let mut records = store.read_json::<Vec<Saved>>(PATH).unwrap().unwrap();
        assert!(
            records[0].expires > SystemTime::now() + std::time::Duration::from_secs(30 * 86400)
        );
        assert!(
            Sessions::restore(store.clone(), vec![])
                .context(&headers, true)
                .user
                .is_none()
        );
        let changed = Principal {
            email: "changed@example.test".into(),
            ..person.clone()
        };
        assert!(
            Sessions::restore(store.clone(), vec![changed])
                .context(&headers, true)
                .user
                .is_none()
        );
        let restored = open();
        assert!(restored.context(&headers, false).user.is_none());
        let active = restored.context(&headers, true);
        assert_eq!(active.user, Some(person.clone()));
        (active.end)();
        assert!(open().context(&headers, true).user.is_none());
        records[0].expires = SystemTime::UNIX_EPOCH;
        store.write_json(PATH, &records).unwrap();
        assert!(open().context(&headers, true).user.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_sign_in_on_the_own_computer_outlives_a_restart_in_its_own_scope_only() {
        let root = std::env::temp_dir().join(format!("hh-session-local-{}", std::process::id()));
        let store = Store::new(root.clone(), 1024 * 1024);
        let person = Principal {
            id: "u".into(),
            name: "Mira".into(),
            email: "mira@example.test".into(),
            owner: true,
        };
        let open = || Sessions::restore(store.clone(), vec![person.clone()]);
        let sign_in = |remote| {
            let cookie = (open().context(&HeaderMap::new(), remote).begin)(person.clone()).unwrap();
            let mut headers = HeaderMap::new();
            let pair = cookie.split(';').next().unwrap();
            headers.insert(header::COOKIE, pair.parse().unwrap());
            headers
        };
        let local = sign_in(false);
        let outside = sign_in(true);
        let restored = open();
        assert_eq!(restored.context(&local, false).user, Some(person.clone()));
        assert!(restored.context(&local, true).user.is_none());
        assert_eq!(restored.context(&outside, true).user, Some(person.clone()));
        assert!(restored.context(&outside, false).user.is_none());
        (restored.context(&local, false).end)();
        assert!(open().context(&local, false).user.is_none());
        // The version before this one, after a roll back, reads what is written here.
        #[derive(Deserialize)]
        struct Before {
            #[serde(rename = "origin")]
            _origin: String,
        }
        assert!(store.read_json::<Vec<Before>>(PATH).unwrap().is_some());
        // A row written before the kind was kept is an outside one.
        let mut rows = store
            .read_json::<Vec<serde_json::Value>>(PATH)
            .unwrap()
            .unwrap();
        for row in &mut rows {
            row.as_object_mut().unwrap().remove("external");
        }
        store.write_json(PATH, &rows).unwrap();
        assert_eq!(open().context(&outside, true).user, Some(person.clone()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_sign_in_that_cannot_be_saved_leaves_the_saved_sessions() {
        let root = std::env::temp_dir().join(format!("hh-session-full-{}", std::process::id()));
        let person = Principal {
            id: "u".into(),
            name: "Mira".into(),
            email: "mira@example.test".into(),
            owner: false,
        };
        let sign_in = || {
            let store = Store::new(root.clone(), 1024 * 1024);
            let sessions = Sessions::restore(store, vec![person.clone()]);
            (sessions.context(&HeaderMap::new(), true).begin)(person.clone())
        };
        assert!(sign_in().is_some());
        let saved = std::fs::read(root.join(PATH)).unwrap();
        disk_takes(&root, false);
        assert!(sign_in().is_none());
        disk_takes(&root, true);
        assert_eq!(std::fs::read(root.join(PATH)).unwrap(), saved);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_full_disk_neither_keeps_a_sign_in_that_ended_nor_the_owner_out() {
        let root = std::env::temp_dir().join(format!("hh-session-ended-{}", std::process::id()));
        let store = Store::new(root.clone(), 1024 * 1024);
        let owner = Principal {
            id: "u".into(),
            name: "Mira".into(),
            email: "mira@example.test".into(),
            owner: true,
        };
        let sessions = Sessions::restore(store, vec![owner.clone()]);
        let sign_in = || (sessions.context(&HeaderMap::new(), false).begin)(owner.clone());
        assert!(sign_in().is_some());
        for session in super::super::lock_live(&sessions.live).values_mut() {
            session.expiry = SystemTime::UNIX_EPOCH;
        }
        disk_takes(&root, false);
        assert!(sign_in().is_some());
        disk_takes(&root, true);
        sessions.drop_saved();
        assert!(!root.join(PATH).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accounts_that_cannot_be_read_leave_the_saved_sessions_and_let_people_in() {
        let root = std::env::temp_dir().join(format!("hh-session-unread-{}", std::process::id()));
        let store = Store::new(root.clone(), 1024 * 1024);
        store.write_json(PATH, &"saved earlier").unwrap();
        let saved = std::fs::read(root.join(PATH)).unwrap();
        let unread = StoreError::Io(std::io::Error::other("broken"));
        let sessions = Sessions::of_accounts(store, Err(unread));
        let person = Principal {
            id: "u".into(),
            name: "Mira".into(),
            email: "mira@example.test".into(),
            owner: true,
        };
        assert!((sessions.context(&HeaderMap::new(), true).begin)(person).is_some());
        assert_eq!(std::fs::read(root.join(PATH)).unwrap(), saved);
        std::fs::remove_dir_all(root).unwrap();
    }
}
