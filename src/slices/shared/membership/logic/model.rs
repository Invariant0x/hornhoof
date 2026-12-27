use app_core::access::Principal;
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::{Failure, Result};

pub const OWNER: &str = "captain";
const INVITE_SECONDS: u64 = 24 * 60 * 60;
const MAX_PENDING: usize = 128;
pub const BAD_LINK: Failure = Failure(
    StatusCode::FORBIDDEN,
    "Check the address and the link. If they are right, ask for a new invitation.",
);
pub const WRONG_ADDRESS: Failure = Failure(
    StatusCode::MISDIRECTED_REQUEST,
    "Open the invitation at the ship's public address.",
);
pub const NO_ACCESS: Failure = Failure(StatusCode::FORBIDDEN, "Only the owner can do this.");
pub const BUSY: Failure = Failure(
    StatusCode::TOO_MANY_REQUESTS,
    "Too many attempts. Try again in a minute.",
);

#[derive(Default)]
pub struct Window(VecDeque<(Instant, String)>);

impl Window {
    pub fn admit(&mut self, key: &str) -> Result<()> {
        let now = Instant::now();
        while self
            .0
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) >= Duration::from_secs(60))
        {
            self.0.pop_front();
        }
        if self.0.len() >= 36 || self.0.iter().filter(|(_, email)| email == key).count() >= 8 {
            return Err(BUSY);
        }
        self.0.push_back((now, key.to_owned()));
        Ok(())
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| Failure::INTERNAL)?;
    Ok(bytes)
}

pub fn email(input: &str) -> Result<String> {
    let invalid = Failure(StatusCode::UNPROCESSABLE_ENTITY, "Give an email address.");
    let value = input.trim().to_ascii_lowercase();
    let (local, domain) = value.split_once('@').ok_or(invalid)?;
    if value.len() > 254
        || local.len() > 64
        || local.is_empty()
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&c))
        || !domain.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(invalid);
    }
    Ok(value)
}

pub fn profile(name: &str) -> Result<String> {
    let name = name.trim();
    if !(1..=64).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        return Err(Failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Give a name of up to 64 characters.",
        ));
    }
    Ok(name.to_owned())
}

// Deserializing older accounts ignores their obsolete password_hash. The next
// successful document write omits it without changing member IDs.
fn token_digest(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

#[derive(Deserialize, Serialize)]
struct Account {
    id: String,
    name: String,
    email: String,
}

impl Account {
    fn principal(&self) -> Principal {
        Principal {
            id: self.id.clone(),
            name: self.name.clone(),
            email: self.email.clone(),
            owner: self.id == OWNER,
        }
    }
}

// The public invitation ID is independently random. It authorises nothing.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub id: String,
    pub email: String,
    pub expires_at: u64,
    #[serde(default)]
    pub login: bool,
}

#[derive(Serialize, Deserialize)]
struct Invitation {
    info: Pending,
    digest: String,
    #[serde(default)]
    audience: Option<String>,
}

#[derive(Serialize)]
pub struct Issued {
    pub invitation: Pending,
    pub token: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Membership {
    accounts: Vec<Account>,
    invitations: Vec<Invitation>,
    /// The owner signed out at the ship's own computer: it no longer opens their profile by itself until a
    /// link signs them in there again.
    #[serde(default)]
    pub signed_out_here: bool,
}

impl Membership {
    /// Drops the invitations made for another public address. With none known (at this computer, the tunnel
    /// not up) nothing is dropped.
    pub fn select_audience(&mut self, audience: Option<&str>) {
        if audience.is_some() {
            self.invitations
                .retain(|i| i.audience.as_deref() == audience);
        }
    }
    /// Whether this good invitation was made for another, public, address than the one it is opened at.
    pub fn meant_elsewhere(
        &self,
        email: &str,
        token: &str,
        audience: Option<&str>,
        now: u64,
    ) -> bool {
        let digest = token_digest(token);
        self.invitations.iter().any(|i| {
            i.info.expires_at > now
                && i.info.email == email
                && i.digest == digest
                && i.audience.is_some()
                && i.audience.as_deref() != audience
        })
    }

    pub fn new_installation(&self) -> bool {
        self.accounts.is_empty()
    }

    pub fn members(&self) -> impl Iterator<Item = Principal> + '_ {
        self.accounts.iter().map(Account::principal)
    }

    pub fn principal(&self, given: Option<&Principal>) -> Option<Principal> {
        let given = given?;
        self.accounts
            .iter()
            .find(|a| a.id == given.id && a.email == given.email)
            .map(Account::principal)
    }

    pub fn owner(&self, given: Option<&Principal>) -> Result<()> {
        if given.is_some_and(|user| user.owner && user.id == OWNER)
            && self.principal(given).is_some_and(|user| user.owner)
        {
            Ok(())
        } else {
            Err(NO_ACCESS)
        }
    }

    pub fn by_email(&self, address: &str) -> Option<Principal> {
        self.accounts
            .iter()
            .find(|a| a.email == address)
            .map(Account::principal)
    }
    pub fn rename(
        &mut self,
        actor: Option<&Principal>,
        name: String,
        email: &str,
    ) -> Result<Principal> {
        let user = self.principal(actor).ok_or(BAD_LINK)?;
        if user.email != email {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Confirm the new email with the link.",
            ));
        }
        let account = self
            .accounts
            .iter_mut()
            .find(|a| a.id == user.id)
            .ok_or(BAD_LINK)?;
        account.name = name;
        Ok(account.principal())
    }

    /// Both requesting and confirming a change happen under the membership lock.
    pub fn available(&self, email: &str, now: u64) -> Result<()> {
        if self.accounts.iter().any(|a| a.email == email)
            || self
                .invitations
                .iter()
                .any(|i| i.info.email == email && i.info.expires_at > now)
        {
            return Err(Failure(
                StatusCode::CONFLICT,
                "This address is already in use.",
            ));
        }
        Ok(())
    }

    pub fn change_email(&mut self, user: &Principal, email: String, now: u64) -> Result<Principal> {
        self.available(&email, now)?;
        let account = self
            .accounts
            .iter_mut()
            .find(|a| a.id == user.id && a.email == user.email)
            .ok_or(BAD_LINK)?;
        account.email = email;
        Ok(account.principal())
    }

    pub fn pending(&self, now: u64) -> Vec<Pending> {
        self.invitations
            .iter()
            .filter(|entry| entry.info.expires_at > now)
            .map(|entry| entry.info.clone())
            .collect()
    }

    pub fn invite(&mut self, email: String, now: u64, audience: Option<String>) -> Result<Issued> {
        self.select_audience(audience.as_deref());
        self.invitations.retain(|entry| entry.info.expires_at > now);
        if self
            .invitations
            .iter()
            .any(|entry| entry.info.email == email)
        {
            return Err(Failure(
                StatusCode::CONFLICT,
                "A link is already issued. To create a new one, revoke the current one.",
            ));
        }
        if self.invitations.len() >= MAX_PENDING {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Too many invitations. Revoke the links you do not need.",
            ));
        }
        let token = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let invitation = Pending {
            id: URL_SAFE_NO_PAD.encode(random::<16>()?),
            email,
            expires_at: now + INVITE_SECONDS,
            login: false,
        };
        self.invitations.push(Invitation {
            info: invitation.clone(),
            digest: token_digest(&token),
            audience,
        });
        Ok(Issued { invitation, token })
    }

    pub fn revoke(&mut self, id: &str) {
        self.invitations.retain(|entry| entry.info.id != id);
    }

    /// F101: the account goes with the invitations for its address; its sessions end with it, since a
    /// session is good only while its account is there. `false`: there is none.
    pub fn remove(&mut self, id: &str) -> bool {
        let Some(at) = self.accounts.iter().position(|a| a.id == id) else {
            return false;
        };
        let gone = self.accounts.remove(at);
        self.invitations.retain(|i| i.info.email != gone.email);
        true
    }

    pub fn eligible(&self, email: &str, token: Option<&str>, now: u64) -> Result<()> {
        match token {
            None if self.new_installation() => Ok(()),
            None => Err(Failure(
                StatusCode::CONFLICT,
                "The owner is already registered. Sign in to the profile.",
            )),
            Some(token) => {
                let digest = token_digest(token);
                if token.len() == 43
                    && !self.new_installation()
                    && !self.accounts.iter().any(|a| a.email == email)
                    && self.invitations.iter().any(|entry| {
                        entry.info.expires_at > now
                            && entry.info.email == email
                            && entry.digest == digest
                    })
                {
                    Ok(())
                } else {
                    Err(BAD_LINK)
                }
            }
        }
    }

    // Eligibility and removal of a one-use invitation share the document lock.
    pub fn register(
        &mut self,
        email: String,
        name: String,
        token: Option<&str>,
        now: u64,
    ) -> Result<Principal> {
        self.eligible(&email, token, now)?;
        let id = if token.is_some() {
            format!("member-{}", URL_SAFE_NO_PAD.encode(random::<16>()?))
        } else {
            OWNER.to_owned()
        };
        self.invitations
            .retain(|entry| entry.info.expires_at > now && entry.info.email != email);
        let account = Account { id, name, email };
        let user = account.principal();
        self.accounts.push(account);
        Ok(user)
    }
}

const LOGIN_SECONDS: u64 = 600;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Scope {
    pub external: bool,
    pub audience: String,
}

#[derive(PartialEq)]
pub(super) enum Purpose {
    Login,
    Manual,
    ChangeEmail(String),
}

struct Grant {
    user: Principal,
    scope: Scope,
    info: Pending,
    purpose: Purpose,
}

// A raw sign-in token exists only for delivery. Login links expire when the
// process exits. Persistent invitations have a distinct lifetime and purpose.
#[derive(Default)]
pub(super) struct Links(HashMap<[u8; 32], Grant>);
impl Links {
    pub fn issue(
        &mut self,
        user: Principal,
        scope: Scope,
        purpose: Purpose,
        now: u64,
    ) -> Result<Issued> {
        self.0.retain(|_, link| link.info.expires_at > now);
        if purpose == Purpose::Manual && user.owner {
            return Err(NO_ACCESS);
        }
        // Only the most recent change for this account may take effect, regardless of the requesting tab.
        let replaces = |entry: &Grant| {
            entry.user.id == user.id
                && match (&purpose, &entry.purpose) {
                    (Purpose::ChangeEmail(_), Purpose::ChangeEmail(_)) => true,
                    _ => purpose == entry.purpose && scope == entry.scope,
                }
        };
        if let Some(previous) = self.0.values().find(|entry| replaces(entry)) {
            if purpose == Purpose::Manual {
                return Err(Failure(
                    StatusCode::CONFLICT,
                    "A link is already issued. Revoke it before creating a new one.",
                ));
            }
            if purpose == Purpose::Login && previous.info.expires_at > now + LOGIN_SECONDS - 30 {
                return Err(BUSY);
            }
        }
        if self.0.len() >= MAX_PENDING * 2 {
            return Err(BUSY);
        }
        let token = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let invitation = Pending {
            id: URL_SAFE_NO_PAD.encode(random::<16>()?),
            email: user.email.clone(),
            expires_at: now + LOGIN_SECONDS,
            login: true,
        };
        self.0.retain(|_, entry| !replaces(entry));
        self.0.insert(
            Sha256::digest(token.as_bytes()).into(),
            Grant {
                scope,
                user,
                info: invitation.clone(),
                purpose,
            },
        );
        Ok(Issued { invitation, token })
    }
    /// Whose link this is and the address it changes to. It stays good until `spend`: an answer that failed is asked again.
    pub fn redeem(
        &self,
        doc: &Membership,
        token: &str,
        scope: &Scope,
        now: u64,
        viewer: Option<&Principal>,
    ) -> Option<(Principal, Option<String>)> {
        let key: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let link = self.0.get(&key)?;
        if link.info.expires_at <= now || &link.scope != scope {
            return None;
        }
        let user = doc.principal(Some(&link.user))?;
        if let Some(viewer) = viewer
            && (!matches!(link.purpose, Purpose::ChangeEmail(_))
                || viewer.id != user.id
                || viewer.email != user.email)
        {
            return None;
        }
        let change = match &link.purpose {
            Purpose::ChangeEmail(email) => Some(email.clone()),
            _ => None,
        };
        Some((user, change))
    }
    pub fn spend(&mut self, token: &str) {
        self.0
            .remove::<[u8; 32]>(&Sha256::digest(token.as_bytes()).into());
    }
    pub fn pending(&self, scope: &Scope, now: u64) -> Vec<Pending> {
        self.0
            .values()
            .filter(|g| {
                g.purpose == Purpose::Manual && g.info.expires_at > now && &g.scope == scope
            })
            .map(|g| g.info.clone())
            .collect()
    }
    pub fn revoke(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0
            .retain(|_, g| g.purpose != Purpose::Manual || g.info.id != id);
        self.0.len() < before
    }
    pub fn invalidate(&mut self, id: &str) {
        self.0.retain(|_, link| link.user.id != id)
    }
}
