//! What the bot says on its own: greetings, refusals and the captain's question about a group. The words are the
//! table both messengers share (`ports/linking.rs`); they leave by `channel.send` under the ship's own name.

use super::engine::{Engine, Out};
use super::model::{Group, Link};
use app_platform::ports::linking::{may_notice, notice_text};
use serde_json::{Value, json};

/// One line of the bot into a chat. The same `key` is said once.
pub(super) struct Said<'a> {
    pub key: String,
    pub chat: i64,
    pub text: String,
    pub connection: &'a str,
    pub button: Option<Value>,
}

impl Engine {
    /// `None`: the core cannot take it now.
    pub(super) async fn say(&self, said: Said<'_>) -> Option<()> {
        let mut message = json!({ "text": said.text });
        if let Some(button) = said.button {
            message["telegram"] = json!({ "buttons": [[button]] });
        }
        self.send_out(Out {
            on: None,
            connection: said.connection,
            key: said.key,
            chat: said.chat,
            thread: None,
            message,
        })
        .await
    }

    /// The captain reads the ship's language; others the one their Telegram names, and the ship's when it names
    /// none.
    pub(super) fn tongue_of(&self, captain: bool, own: &str) -> String {
        let ship = self.directory.locale();
        ship.filter(|_| captain || own.is_empty())
            .unwrap_or_else(|| own.to_owned())
    }

    /// A refusal or a hint, at most one to an account in the window of `may_notice`.
    pub(super) async fn hint(
        &self,
        connection: &str,
        to: i64,
        lang: &str,
        key: &str,
    ) -> Option<()> {
        let now = self.now();
        let account = to.to_string();
        let mut noticed = self.noticed.lock().ok()?.clone();
        if !may_notice(&mut noticed, &account, now) {
            return Some(());
        }
        let said = Said {
            key: format!("hint-{to}-{now}"),
            chat: to,
            text: notice_text(key, lang, "Telegram"),
            connection,
            button: None,
        };
        self.say(said).await?;
        may_notice(&mut *self.noticed.lock().ok()?, &account, now);
        Some(())
    }

    /// The answer to «Start», after the topics of the person are made; a captain without a group in use gets the
    /// button that adds the bot to one.
    pub(super) async fn greet(
        &self,
        connection: &str,
        link: &Link,
        captain: bool,
        event: &str,
    ) -> Option<()> {
        self.brought
            .store(0, std::sync::atomic::Ordering::Relaxed);
        self.keep_up().await;
        let lang = self.tongue_of(captain, &link.lang);
        let found = self.read(|s| {
            let bare = s.groups.values().all(|g| g.topics.is_empty());
            (s.bot.as_ref().map(|b| b.username.clone()), bare)
        });
        let (bot, bare) = found.ok()?;
        let choose = captain && bare;
        let button = choose.then(|| {
            // The person picks a group, and Telegram adds the bot to it with these rights.
            let url = format!(
                "https://t.me/{}?startgroup=ship&admin=manage_topics+restrict_members",
                bot.unwrap_or_default()
            );
            json!({ "text": notice_text("choose_group", &lang, "Telegram"), "url": url })
        });
        let key = if choose { "greeting_group" } else { "greeting" };
        let said = Said {
            key: format!("{connection}-{event}"),
            chat: link.telegram_id,
            text: notice_text(key, &lang, "Telegram"),
            connection,
            button,
        };
        self.say(said).await
    }

    /// A group the captain did not bring the bot into is theirs only by their own press: asked once, and not while
    /// the captain's own group is in use. Being an admin there is not enough, anybody can make such a group and
    /// read the ship's talks in it.
    pub(super) async fn ask_about_groups(&self, connection: &str, link: &Link) -> Option<()> {
        let captain = link.telegram_id;
        let groups = self.read(|s| {
            // A group in use from before it was recorded who brought the bot stays, too.
            let kept =
                |g: &Group| !g.topics.is_empty() && g.added_by.is_none_or(|by| by == captain);
            if s.groups.values().any(kept) {
                return Vec::new();
            }
            let open = s.groups.iter();
            let open =
                open.filter(|(_, g)| g.added_by != Some(captain) && g.asked != Some(captain));
            open.map(|(c, g)| (c.clone(), g.title.clone())).collect()
        });
        let lang = self.tongue_of(true, &link.lang);
        for (chat, title) in groups.ok()? {
            let label = notice_text("take_button", &lang, "Telegram");
            let said = Said {
                key: format!("take-{chat}-{captain}-{}", self.now()),
                chat: captain,
                text: notice_text("take_group", &lang, "Telegram").replace("{g}", &title),
                connection,
                button: Some(json!({ "text": label, "callback_data": format!("take:{chat}") })),
            };
            self.say(said).await?;
            self.change(|s| {
                if let Some(group) = s.groups.get_mut(&chat) {
                    group.asked = Some(captain);
                }
            })
            .ok()?;
        }
        Some(())
    }

    /// Asks the captain about the groups somebody else brought the bot into.
    pub(super) async fn ask_captain(&self, bot_id: i64) -> Option<()> {
        let links = self.read(|s| s.links.clone()).ok()?;
        let (_, link) = self.captain(&links)?;
        self.goes_on(bot_id).then_some(())?;
        self.ask_about_groups(&self.connection()?, link).await
    }
}
