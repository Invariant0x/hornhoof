//! Files of a message into the letter, and files of a letter out to Telegram.

use super::talk::event;
use super::*;

const ID: &str = "000000000000000000000000000000aa";

#[tokio::test]
async fn a_members_photo_arrives_as_its_caption_and_the_line_of_its_file() {
    let w = world();
    w.link("eve", 501);
    let written = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&written);
    w.company.respond(move |_, _, body| {
        kept.lock().unwrap().push(body.clone().unwrap());
        Ok((201, json!({})))
    });
    let mut said = event("1", 501, "", "look");
    said["message"]["files"] =
        json!([{"name": "photo.jpg", "data_b64": "eHh4", "mime": "image/jpeg"}]);
    said["message"]["telegram"]["location"] = json!({"latitude": 1});
    assert_eq!(w.engine.take(&said).await, Some(true));
    let file = format!("[[hh-file:{:032x}:3:image/jpeg:photo.jpg]]", 1);
    let text = format!("look\n[Telegram] {{\"location\":{{\"latitude\":1}}}}\n{file}");
    assert_eq!(written.lock().unwrap()[0]["text"], text);
    assert_eq!(w.media.kept.lock().unwrap()[0]["thread"], "direct:mira");
}

#[tokio::test]
async fn nothing_of_a_strangers_file_is_kept() {
    let w = world();
    let mut said = event("1", 700, "", "");
    said["message"]["files"] = json!([{"name": "a.pdf", "data_b64": "eHh4", "mime": "x/y"}]);
    assert_eq!(w.engine.take(&said).await, Some(false));
    assert!(w.media.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_line_with_files_goes_with_its_words_over_the_first_file() {
    let w = world();
    w.link("eve", 501);
    let carried = json!({"outcome": "carried", "name": "a.txt", "type": "text/plain", "data": "eHh4"});
    let large = json!({"outcome": "carried", "name": "film.mp4", "type": "video/mp4"});
    let large_id = "000000000000000000000000000000bb";
    w.media.files.lock().unwrap().insert(ID.into(), carried);
    w.media.files.lock().unwrap().insert(large_id.into(), large);
    let gone = "000000000000000000000000000000cc";
    let text = format!(
        "here\n[[hh-file:{ID}:3:text/plain:a.txt]]\n[[hh-file:{large_id}:3:video/mp4:film.mp4]]\n[[hh-file:{gone}:3:text/plain:b]]"
    );
    let at = w.state().links["eve"].linked_at + 1;
    w.company.respond(move |_, _, _| {
        let from = json!({"kind": "agent", "id": "mira", "name": "Mira"});
        let letter = json!({"from": from, "to": ["eve"], "text": text.clone(), "at": at});
        Ok((200, json!({"letters": [letter]})))
    });
    w.engine.carry().await;
    let sent = w.core.asked("channel.send");
    let messages: Vec<&Value> = sent.iter().map(|s| &s["message"]).collect();
    let signed = json!({"name": "Mira"});
    let file = json!({"name": "a.txt", "data_b64": "eHh4", "mime": "text/plain"});
    assert_eq!(
        messages,
        [
            &json!({"text": "here", "files": [file], "telegram": signed}),
            &json!({"text": "⚠ A file was not sent: film.mp4 is too large for Telegram.", "telegram": signed}),
            &json!({"text": "⚠ A file was not sent: this conversation does not have it.", "telegram": signed}),
        ]
    );
    assert_eq!(sent[0]["outgoing_id"], format!("telegram-999-{at}-501-f0"));
    // Without its first file the words and the line that says so are one message.
    w.media.files.lock().unwrap().remove(ID);
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().after = None)
        .unwrap();
    w.core.asked.lock().unwrap().clear();
    w.engine.carry().await;
    assert_eq!(
        w.core.asked("channel.send")[0]["message"]["text"],
        "here\n⚠ A file was not sent: this conversation does not have it."
    );
}

#[tokio::test]
async fn a_letter_of_files_alone_goes_and_the_same_letter_again_is_the_same_sends() {
    let w = world();
    w.link("eve", 501);
    let carried = json!({"outcome": "carried", "name": "a.txt", "type": "text/plain", "data": "eHh4"});
    w.media.files.lock().unwrap().insert(ID.into(), carried);
    let at = w.state().links["eve"].linked_at + 1;
    let text = format!("[[hh-file:{ID}:3:text/plain:a.txt]]");
    w.company.respond(move |_, _, _| {
        let from = json!({"kind": "agent", "id": "mira", "name": "Mira"});
        let letter = json!({"from": from, "to": ["eve"], "text": text.clone(), "at": at});
        Ok((200, json!({"letters": [letter]})))
    });
    w.engine.carry().await;
    // As after a restart that lost the place in the chat.
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().after = None)
        .unwrap();
    w.engine.carry().await;
    let sent = w.core.asked("channel.send");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
    assert_eq!(sent[0]["message"]["files"][0]["name"], "a.txt");
}
