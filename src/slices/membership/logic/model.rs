use app_core::access::Principal;
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{Failure, Result};

pub const OWNER: &str = "captain";
const INVITE_SECONDS: u64 = 24 * 60 * 60;
const MAX_PENDING: usize = 128;
pub const BAD_LINK: Failure = Failure(
    StatusCode::FORBIDDEN,
    "Проверьте адрес и ссылку. Если они верны, попросите новое приглашение.",
);
pub const NO_ACCESS: Failure =
    Failure(StatusCode::FORBIDDEN, "Действие доступно только владельцу.");
pub const BUSY: Failure = Failure(
    StatusCode::TOO_MANY_REQUESTS,
    "Слишком много попыток. Попробуйте через минуту.",
);

pub fn timestamp() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Failure::INTERNAL)
}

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
    let invalid = Failure(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Укажите адрес электронной почты.",
    );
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
            "Укажите имя до 64 символов.",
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
    pub login: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Membership {
    accounts: Vec<Account>,
    invitations: Vec<Invitation>,
}

impl Membership {
    pub fn select_audience(&mut self, audience: Option<&str>) {
        self.invitations
            .retain(|i| i.audience.as_deref() == audience);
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
    pub fn edit(
        &mut self,
        actor: Option<&Principal>,
        name: String,
        email: String,
        now: u64,
    ) -> Result<Principal> {
        self.owner(actor)?;
        if self
            .accounts
            .iter()
            .any(|a| a.id != OWNER && a.email == email)
            || self
                .invitations
                .iter()
                .any(|i| i.info.email == email && i.info.expires_at > now)
        {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Этот адрес уже используется.",
            ));
        }
        let owner = self
            .accounts
            .iter_mut()
            .find(|a| a.id == OWNER)
            .ok_or(NO_ACCESS)?;
        owner.name = name;
        owner.email = email;
        Ok(owner.principal())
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
        if self.accounts.iter().any(|a| a.email == email) {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Сотрудник с этим адресом уже в команде.",
            ));
        }
        if self
            .invitations
            .iter()
            .any(|entry| entry.info.email == email)
        {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Ссылка уже выдана. Чтобы создать новую, отзовите действующую.",
            ));
        }
        if self.invitations.len() >= MAX_PENDING {
            return Err(Failure(
                StatusCode::CONFLICT,
                "Слишком много приглашений. Отзовите ненужные ссылки.",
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
        Ok(Issued {
            invitation,
            token,
            login: false,
        })
    }

    pub fn revoke(&mut self, id: &str) {
        self.invitations.retain(|entry| entry.info.id != id);
    }

    pub fn eligible(&self, email: &str, token: Option<&str>, now: u64) -> Result<()> {
        match token {
            None if self.new_installation() => Ok(()),
            None => Err(Failure(
                StatusCode::CONFLICT,
                "Владелец уже зарегистрирован. Войдите в профиль.",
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

struct Grant {
    user: Principal,
    scope: Scope,
    info: Pending,
    manual: bool,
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
        manual: bool,
        now: u64,
    ) -> Result<Issued> {
        self.0.retain(|_, link| link.info.expires_at > now);
        if manual && user.owner {
            return Err(NO_ACCESS);
        }
        if let Some(previous) = self.0.values().find(|entry| {
            entry.user.id == user.id && entry.scope == scope && entry.manual == manual
        }) {
            if manual {
                return Err(Failure(
                    StatusCode::CONFLICT,
                    "Ссылка уже выдана. Отзовите её перед созданием новой.",
                ));
            }
            if previous.info.expires_at > now + LOGIN_SECONDS - 30 {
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
        self.0.retain(|_, entry| {
            entry.user.id != user.id || entry.scope != scope || entry.manual != manual
        });
        self.0.insert(
            Sha256::digest(token.as_bytes()).into(),
            Grant {
                scope,
                user,
                info: invitation.clone(),
                manual,
            },
        );
        Ok(Issued {
            invitation,
            token,
            login: true,
        })
    }
    pub fn redeem(
        &mut self,
        doc: &Membership,
        token: &str,
        scope: &Scope,
        now: u64,
    ) -> Option<Principal> {
        let key: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let link = self.0.get(&key)?;
        if link.info.expires_at <= now || &link.scope != scope {
            return None;
        }
        let user = doc.principal(Some(&link.user))?;
        self.0.remove(&key);
        Some(user)
    }
    pub fn pending(&self, scope: &Scope, now: u64) -> Vec<Pending> {
        self.0
            .values()
            .filter(|g| g.manual && g.info.expires_at > now && &g.scope == scope)
            .map(|g| g.info.clone())
            .collect()
    }
    pub fn revoke(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|_, g| !g.manual || g.info.id != id);
        self.0.len() < before
    }
    pub fn invalidate(&mut self, id: &str) {
        self.0.retain(|_, link| link.user.id != id)
    }
}
