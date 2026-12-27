//! Bounded subset of packages/protocol/src/phones.ts and apps/node/src/phones/adb.ts.
//! Every Android verb and destination is fixed here. User text is stdin, never code.
use super::{
    Error, Result,
    adb::{Adb, Binding, PNG_LIMIT},
    session::PauseGate,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Operation {
    Tap {
        x: u16,
        y: u16,
    },
    Swipe {
        x: u16,
        y: u16,
        to_x: u16,
        to_y: u16,
        ms: u16,
    },
    Key {
        key: Key,
    },
    Text {
        text: String,
    },
    Draft {
        text: String,
        photo: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Key {
    Back,
    Home,
}

/// Refuses what is not a whole picture of a screen.
pub(super) fn dimensions(png: &[u8]) -> Result<()> {
    if png.len() < 45
        || png.len() > PNG_LIMIT
        || !png.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR")
        || !png.ends_with(b"\x00\x00\x00\x00IEND\xaeB\x60\x82")
    {
        return Err(Error::Screen);
    }
    let w = u32::from_be_bytes(png[16..20].try_into().map_err(|_| Error::Screen)?);
    let h = u32::from_be_bytes(png[20..24].try_into().map_err(|_| Error::Screen)?);
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 24_000_000 {
        return Err(Error::Screen);
    }
    Ok(())
}

/// The most of a text typed at once, in bytes.
pub(super) const TEXT_MOST: usize = 4096;

fn decode_photo(raw: &str) -> Result<Vec<u8>> {
    if raw.len() > 2 * 1024 * 1024 {
        return Err(Error::Photo);
    }
    let bytes = STANDARD.decode(raw).map_err(|_| Error::Photo)?;
    if bytes.len() < 32 || !bytes.starts_with(&[255, 216, 255]) || !bytes.ends_with(&[255, 217]) {
        return Err(Error::Photo);
    }
    // The browser re-encodes a selected file to a bounded JPEG without EXIF.
    let mut i = 2;
    while i + 9 < bytes.len() && bytes[i] == 255 {
        let marker = bytes[i + 1];
        let n = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if n < 2 || i + 2 + n > bytes.len() || marker == 0xe1 {
            break;
        }
        if matches!(marker, 0xc0 | 0xc2) && n >= 8 {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]);
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]);
            if (1..=1920).contains(&w) && (1..=1920).contains(&h) {
                return Ok(bytes);
            }
            break;
        }
        i += 2 + n;
    }
    Err(Error::Photo)
}

/// The longest drag, in milliseconds: shorter than the time a command has.
const SWIPE_MOST: u16 = 5000;

const IMAGES: &str = "content://media/external/images/media";
const SHARE: &str = r#"body=$(cat) || exit 1; am start -W -a android.intent.action.SEND --es android.intent.extra.TEXT "$body""#;

fn row_id(value: &str) -> Result<u64> {
    value
        .trim()
        .strip_prefix("Row: 0 _id=")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|id| *id > 0)
        .ok_or(Error::Photo)
}

fn photo_error(err: Error) -> Error {
    match err {
        Error::Timeout | Error::Gone | Error::Changed | Error::Unverified => err,
        _ => Error::Photo,
    }
}

impl Adb {
    // A photo is copied only when the owner explicitly opens an image draft.
    // No phone file picker or arbitrary content URI is accepted by the server.
    async fn attach(
        &self,
        binding: &Binding,
        bytes: &[u8],
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<u64> {
        let mut random = [0_u8; 16];
        OsRng.fill_bytes(&mut random);
        let name = format!("Hornhoof-{:032x}.jpg", u128::from_be_bytes(random));
        let user = binding.identity.user;
        let t = binding.device.transport;
        let insert = format!(
            "content insert --user {user} --uri {IMAGES} --bind _display_name:s:{name} --bind mime_type:s:image/jpeg"
        );
        let select = format!(
            "content query --user {user} --uri {IMAGES} --projection _id --where \"_display_name='{name}'\""
        );
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.verify(binding).await?;
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.shell(t, &insert, &[]).await.map_err(photo_error)?;
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        let id = row_id(&self.shell(t, &select, &[]).await.map_err(photo_error)?)?;
        self.verify(binding).await?;
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.shell(
            t,
            &format!("content write --user {user} --uri {IMAGES}/{id}"),
            bytes,
        )
        .await
        .map_err(photo_error)?;
        // MediaStore may update size asynchronously when the stream closes.
        // Poll only this new item's metadata. Never repeat an insert or write.
        let metadata =
            format!("content query --user {user} --uri {IMAGES}/{id} --projection _size");
        let expected = format!("Row: 0 _size={}", bytes.len());
        for delay in [0, 120, 350] {
            if pause.paused_since(pause_epoch) {
                return Err(Error::Gone);
            }
            if delay != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                if pause.paused_since(pause_epoch) {
                    return Err(Error::Gone);
                }
                self.verify(binding).await?;
            }
            let check = self.shell(t, &metadata, &[]).await.map_err(photo_error)?;
            if check.trim() == expected {
                return Ok(id);
            }
        }
        Err(Error::Photo)
    }

    /// The command of an operation and what it is fed, sent to the phone. Who the phone is was asked when the screen
    /// was opened.
    pub async fn act(
        &self,
        binding: &Binding,
        operation: Operation,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<()> {
        let mut input = Vec::new();
        let mut opens = false;
        let command = match operation {
            Operation::Tap { x, y } => format!("input tap {x} {y}"),
            Operation::Swipe {
                x,
                y,
                to_x,
                to_y,
                ms,
            } if (1..=SWIPE_MOST).contains(&ms) => {
                format!("input swipe {x} {y} {to_x} {to_y} {ms}")
            }
            Operation::Key { key: Key::Home } => "input keyevent KEYCODE_HOME".to_owned(),
            Operation::Key { key: Key::Back } => "input keyevent KEYCODE_BACK".to_owned(),
            Operation::Text { text } => {
                if !(1..=TEXT_MOST).contains(&text.len()) {
                    return Err(Error::Text);
                }
                if pause.paused_since(pause_epoch) {
                    return Err(Error::Gone);
                }
                self.type_text(binding.device.transport, &text).await?;
                return Ok(());
            }
            Operation::Draft { text, photo } => {
                opens = true;
                let (command, body) = self.draft(binding, text, photo, pause, pause_epoch).await?;
                input = body;
                command
            }
            _ => return Err(Error::Invalid),
        };
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        let result = self.shell(binding.device.transport, &command, &input).await;
        if opens {
            match result {
                Ok(raw) if raw.lines().any(|line| line.trim() == "Status: ok") => {}
                Ok(_) => return Err(Error::Share),
                Err(Error::Timeout) => return Err(Error::Timeout),
                Err(_) => return Err(Error::Share),
            }
        } else {
            result?;
        }
        Ok(())
    }

    /// The draft the owner opens; its photo is copied to the phone first.
    async fn draft(
        &self,
        binding: &Binding,
        text: String,
        photo: Option<String>,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<(String, Vec<u8>)> {
        if (text.trim().is_empty() && photo.is_none())
            || text.encode_utf16().count() > 3000
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        {
            return Err(Error::Invalid);
        }
        let command = if let Some(photo) = photo {
            let bytes = decode_photo(&photo)?;
            let id = self.attach(binding, &bytes, pause, pause_epoch).await?;
            format!(
                "{SHARE} -t image/jpeg -d {IMAGES}/{id} --grant-read-uri-permission --eu android.intent.extra.STREAM {IMAGES}/{id}"
            )
        } else {
            format!("{SHARE} -t text/plain")
        };
        Ok((command, text.into_bytes()))
    }
}
