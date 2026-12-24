//! What the two messengers share of linking a person's account: one-time codes, the limit on wrong ones and on
//! hints. The records stay in each messenger's own file; here they are borrowed from its state.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const CODE_TTL_MS: u64 = 10 * 60 * 1000;
/// How long an account that sent its code waits for the person to confirm it in the app.
pub const PENDING_TTL_MS: u64 = 10 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// Wrong codes one account may send in an hour.
const WRONG_PER_SENDER: usize = 5;
/// Wrong codes from all accounts in an hour after which refusals stop being answered; nobody is locked out.
const WRONG_BEFORE_QUIET: usize = 50;
/// One refusal or hint to an account in this time.
const NOTICE_WINDOW_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Code {
    pub digest: String,
    pub member_id: String,
    pub name: String,
    pub owner: bool,
    pub expires_at: u64,
}

/// A request that waits for the person's confirmation.
pub trait Expires {
    fn expires_at(&self) -> u64;
}

/// The linking records of one messenger.
pub struct Linking<'a, P> {
    pub codes: &'a mut Vec<Code>,
    pub pending: &'a mut BTreeMap<String, P>,
    /// Times (ms) of refused codes, by account and, under `*`, in all.
    pub wrong: &'a mut BTreeMap<String, Vec<u64>>,
}

impl<P: Expires> Linking<'_, P> {
    pub fn prune(&mut self, now: u64) {
        self.codes.retain(|c| c.expires_at > now);
        self.pending.retain(|_, p| p.expires_at() > now);
        for times in self.wrong.values_mut() {
            times.retain(|t| t + HOUR_MS > now);
        }
        self.wrong.retain(|_, times| !times.is_empty());
    }

    /// A new code for this person and when it expires: any older one of theirs stops working.
    pub fn issue(
        &mut self,
        member: &str,
        name: &str,
        owner: bool,
        now: u64,
        random: [u8; 16],
    ) -> (String, u64) {
        self.prune(now);
        self.codes.retain(|c| c.member_id != member);
        let code = code_of(random);
        let expires_at = now + CODE_TTL_MS;
        self.codes.push(Code {
            digest: digest(&code),
            member_id: member.to_owned(),
            name: name.to_owned(),
            owner,
            expires_at,
        });
        (code, expires_at)
    }

    /// Takes the code out (it works once) and returns whose it was.
    fn take(&mut self, code: &str, now: u64) -> Option<Code> {
        self.prune(now);
        let wanted = digest(code.trim());
        let at = self.codes.iter().position(|c| same(&c.digest, &wanted))?;
        Some(self.codes.remove(at))
    }

    /// A code seen anywhere but in a private chat is spent and links nobody.
    pub fn burn(&mut self, code: &str, now: u64) {
        let _ = self.take(code, now);
    }

    /// Whose code an account sent, or the machine code of the refusal. A wrong code is counted.
    pub fn redeem(&mut self, sender: &str, code: &str, now: u64) -> Result<Code, &'static str> {
        self.prune(now);
        if self.wrong.get(sender).map_or(0, Vec::len) >= WRONG_PER_SENDER {
            return Err("too_many_attempts");
        }
        self.take(code, now).ok_or_else(|| {
            for key in [sender, "*"] {
                self.wrong.entry(key.to_owned()).or_default().push(now);
            }
            "code_invalid"
        })
    }
}

/// Many wrong codes from many accounts: refusals stop being answered.
pub fn quiet(wrong: &BTreeMap<String, Vec<u64>>) -> bool {
    wrong.get("*").map_or(0, Vec::len) >= WRONG_BEFORE_QUIET
}

/// Whether this account may get another refusal or hint now; records it when so.
pub fn may_notice(noticed: &mut BTreeMap<String, u64>, who: &str, now: u64) -> bool {
    noticed.retain(|_, at| *at + NOTICE_WINDOW_MS > now);
    if noticed.contains_key(who) {
        return false;
    }
    noticed.insert(who.to_owned(), now);
    true
}

/// A code is 16 random bytes in base64url (22 characters, 128 bits).
pub fn code_of(random: [u8; 16]) -> String {
    URL_SAFE_NO_PAD.encode(random)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(code: &str) -> String {
    hex(&Sha256::digest(code.as_bytes()))
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// What a messenger's bot says on its own, in `lang` (`ru`, `pt-BR` or else English): one table for both.
pub fn notice_text(key: &str, lang: &str, messenger: &str) -> String {
    let (ru, en, pt) = match key {
        // Where Slack has more to say than the common sentence: its own way to send a code and its threads.
        "code_invalid" if messenger == "Slack" => (
            "Код не подошёл или истёк. Получите новый в приложении и пришлите сюда так: link <код>.",
            "The code is wrong or expired. Get a new one in the app and send it here as: link <code>.",
            "O código está errado ou expirou. Gere um novo no app e envie aqui assim: link <código>.",
        ),
        "no_agent" if messenger == "Slack" => (
            "Это сообщение не принимает ни один агент. Напишите в тред агента.",
            "No agent takes this message. Write in the thread of an agent.",
            "Nenhum agente recebe esta mensagem. Escreva na thread de um agente.",
        ),
        "not_allowed" if messenger == "Slack" => (
            "Вам нельзя писать этому агенту.",
            "You may not write to this agent.",
            "Você não pode escrever para este agente.",
        ),
        "link_requested" => (
            "Код принят. Подтвердите {m} в приложении Hornhoof.",
            "Code accepted. Confirm {m} in the Hornhoof app.",
            "Código aceito. Confirme o {m} no app Hornhoof.",
        ),
        "too_many_attempts" => (
            "Слишком много попыток. Попробуйте через час.",
            "Too many attempts. Try again in an hour.",
            "Tentativas demais. Tente de novo em uma hora.",
        ),
        "slack_taken" => (
            "Этот {m} уже привязан к другому профилю.",
            "This {m} account is already linked to another profile.",
            "Esta conta do {m} já está vinculada a outro perfil.",
        ),
        "link_revoked" => (
            "Ваш доступ к команде не активен, сообщения не доставляются.",
            "Your access to the team is not active; messages are not delivered.",
            "Seu acesso à equipe não está ativo; as mensagens não são entregues.",
        ),
        "not_linked" if messenger == "Telegram" => (
            "Я вас не знаю. Пусть ваш ник в Telegram впишут в вашу карточку на корабле.",
            "I do not know you. Have your Telegram nick written in your card on the ship.",
            "Não conheço você. Peça para escreverem o seu nick do Telegram no seu cartão na nave.",
        ),
        "not_linked" => (
            "Я вас не знаю: ваш {m} не привязан к кораблю.",
            "I do not know you: your {m} is not linked to the ship.",
            "Não conheço você: seu {m} não está vinculado à nave.",
        ),
        "no_agent" => (
            "Некому передать сообщение: в команде нет такого агента.",
            "Nobody to pass the message to: the team has no such agent.",
            "Ninguém para receber a mensagem: a equipe não tem esse agente.",
        ),
        "too_many_messages" => (
            "Слишком много сообщений подряд. Подождите ответа и напишите снова.",
            "Too many messages in a row. Wait for an answer and write again.",
            "Mensagens demais seguidas. Aguarde a resposta e escreva de novo.",
        ),
        "not_delivered" => (
            "Сообщение не доставлено. Откройте приложение.",
            "The message was not delivered. Open the app.",
            "A mensagem não foi entregue. Abra o app.",
        ),
        _ => (
            "Нет доступа к этой беседе.",
            "You have no access to this conversation.",
            "Você não tem acesso a esta conversa.",
        ),
    };
    let lang = lang.to_lowercase();
    if lang.starts_with("ru") {
        ru
    } else if lang.starts_with("pt") {
        pt
    } else {
        en
    }
    .replace("{m}", messenger)
}
