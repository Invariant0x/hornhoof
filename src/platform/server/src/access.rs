//! The local-owner check of a slice's HTTP handler: one rule for every slice, the texts are the
//! slice's own (the platform adds no text of its own).
use crate::{
    documents::CREW_PREFIX,
    errors::{Refusal, coded},
};
use app_core::access::{Access, Principal};
use axum::{Extension, http::StatusCode};

/// A running line of an agent asks too: its token, its door.
pub mod lines;

/// The signed-in person and whether they came through a public link. An agent is not a person.
pub fn person(access: Option<Extension<Access>>) -> Result<(Principal, bool), Refusal> {
    let unauthorized = || coded(StatusCode::UNAUTHORIZED, "unauthorized");
    let Extension(access) = access.ok_or_else(unauthorized)?;
    let user = access.user.ok_or_else(unauthorized)?;
    if user.id.starts_with(CREW_PREFIX) || user.id.trim().is_empty() {
        return Err(coded(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok((user, access.external))
}

/// The owner, on the local address only.
pub fn local_owner(access: Option<Extension<Access>>) -> Result<Principal, Refusal> {
    match person(access)? {
        (user, false) if user.owner => Ok(user),
        _ => Err(coded(StatusCode::FORBIDDEN, "forbidden")),
    }
}

/// What a slice answers a request that is not its local owner's: one text per case.
#[derive(Clone, Copy, Debug)]
pub struct OwnerOnly<'a> {
    /// No local sign-in (401).
    pub sign_in: &'a str,
    /// From outside the local interface (403).
    pub local_only: &'a str,
    /// Signed in with no user of the project (401).
    pub no_user: &'a str,
    /// A user who is not the owner (403).
    pub owner_only: &'a str,
}

impl<'a> OwnerOnly<'a> {
    /// The local owner passes; anyone else gets the status of the refusal (401: signing in
    /// helps; 403: it does not) and the slice's text for the case.
    pub fn check(&self, access: Option<Extension<Access>>) -> Result<(), (StatusCode, &'a str)> {
        let Some(Extension(access)) = access else {
            return Err((StatusCode::UNAUTHORIZED, self.sign_in));
        };
        if access.external {
            return Err((StatusCode::FORBIDDEN, self.local_only));
        }
        owner(&access, self.no_user, self.owner_only).map(|_| ())
    }
}

fn owner<'a, 'm>(
    access: &'a Access,
    sign_in: &'m str,
    denied: &'m str,
) -> Result<&'a Principal, (StatusCode, &'m str)> {
    match &access.user {
        None => Err((StatusCode::UNAUTHORIZED, sign_in)),
        Some(user) if !user.owner => Err((StatusCode::FORBIDDEN, denied)),
        Some(user) => Ok(user),
    }
}

/// For owner actions with a pause gate. Transport restrictions remain with the route.
pub struct OwnerAction {
    pub paused: &'static str,
    pub sign_in: &'static str,
    pub denied: &'static str,
}

pub type ActionError = (StatusCode, String, &'static str);

impl OwnerAction {
    pub fn authorize<'a>(
        &self,
        access: &'a Access,
        paused: bool,
    ) -> Result<&'a Principal, ActionError> {
        if paused {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                self.paused.to_owned(),
                "paused",
            ));
        }
        owner(access, self.sign_in, self.denied).map_err(|(status, message)| {
            let code = if status == StatusCode::UNAUTHORIZED {
                "unauthorized"
            } else {
                "owner_required"
            };
            (status, message.to_owned(), code)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A3-R3: the local owner passes; no sign-in, outside access, no user and a member who is not
    /// the owner are refused with their status and the slice's own text for each.
    #[test]
    fn only_the_local_owner_passes_and_each_refusal_is_the_slices_text() {
        let texts = OwnerOnly {
            sign_in: "sign in",
            local_only: "local only",
            no_user: "no user",
            owner_only: "owner only",
        };
        let principal = |owner| Principal {
            id: "p".into(),
            name: "P".into(),
            email: "p@example.test".into(),
            owner,
        };
        let access = |user, external| {
            Some(Extension(Access {
                user,
                external,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            }))
        };
        assert_eq!(texts.check(access(Some(principal(true)), false)), Ok(()));
        assert_eq!(
            texts.check(None),
            Err((StatusCode::UNAUTHORIZED, "sign in"))
        );
        assert_eq!(
            texts.check(access(Some(principal(true)), true)),
            Err((StatusCode::FORBIDDEN, "local only"))
        );
        assert_eq!(
            texts.check(access(None, false)),
            Err((StatusCode::UNAUTHORIZED, "no user"))
        );
        assert_eq!(
            texts.check(access(Some(principal(false)), false)),
            Err((StatusCode::FORBIDDEN, "owner only"))
        );
    }
}
