//! How a service that carries the company's talk outside calls the other slices: each call on behalf of one
//! person, checked again by the slice that serves it.

use super::{Caller, Port};
use app_core::{
    access::{Access, Principal},
    relay::Letter,
};
use axum::http::Method;
use serde_json::Value;
use std::{future::Future, pin::Pin, sync::Arc};

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Calls to the API of other slices: the in-process [`Port`] in production.
/// `Err(())` means the call did not reach the owner (not declared yet, or the port is down).
pub trait Company: Send + Sync {
    fn ask<'a>(
        &'a self,
        person: Principal,
        owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>>;
}

impl Company for Port {
    fn ask<'a>(
        &'a self,
        person: Principal,
        owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>> {
        Box::pin(async move {
            let access = Access {
                user: Some(person),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            };
            self.call(owner, method, &sub, Caller::Access(access), body)
                .await
                .map(|(status, value)| (status.as_u16(), value))
                .map_err(|_| ())
        })
    }
}

/// Who a call made for a linked person is made as.
pub fn principal(id: &str, name: &str, owner: bool) -> Principal {
    Principal {
        id: id.to_owned(),
        name: name.to_owned(),
        email: String::new(),
        owner,
    }
}

/// The letter out of the inbox's answer; `None` when the inbox did not give it.
pub fn letter(answer: Result<(u16, Value), ()>) -> Option<Letter> {
    let Ok((200, letter)) = answer else {
        return None;
    };
    Some(Letter {
        state: letter["deliveryState"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        text: letter["responseText"].as_str().map(str::to_owned),
    })
}
