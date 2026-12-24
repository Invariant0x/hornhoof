//! What the two messengers share of what their bots say: the limit on hints and refusals, and their words.

use std::collections::BTreeMap;

/// One refusal or hint to an account in this time.
const NOTICE_WINDOW_MS: u64 = 10 * 60 * 1000;

/// Whether this account may get another refusal or hint now; records it when so.
pub fn may_notice(noticed: &mut BTreeMap<String, u64>, who: &str, now: u64) -> bool {
    noticed.retain(|_, at| *at + NOTICE_WINDOW_MS > now);
    if noticed.contains_key(who) {
        return false;
    }
    noticed.insert(who.to_owned(), now);
    true
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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
