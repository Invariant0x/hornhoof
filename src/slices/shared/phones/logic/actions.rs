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

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Size(pub u32, pub u32);

pub(super) fn dimensions(png: &[u8]) -> Result<Size> {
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
    Ok(Size(w, h))
}

fn inside(size: Size, x: u16, y: u16) -> bool {
    u32::from(x) < size.0 && u32::from(y) < size.1
}

// Android's input text expands %s. Split literal %s at that boundary as
// in V1, without introducing Enter (which could submit a form).
fn phone_text(value: &str) -> Result<Vec<u8>> {
    if value.is_empty() || value.len() > 512 || !value.bytes().all(|b| matches!(b, b' '..=b'~')) {
        return Err(Error::Text);
    }
    let mut output = Vec::with_capacity(value.len() + 1);
    let mut count = 0;
    let mut lines = 1;
    for b in value.bytes() {
        if count >= 48 || (b == b's' && output.last() == Some(&b'%')) {
            output.push(b'\n');
            count = 0;
            lines += 1;
        }
        if b == b' ' {
            output.extend_from_slice(b"%s");
        } else {
            output.push(b);
        }
        count += 1;
    }
    if lines > 12 {
        return Err(Error::Text);
    }
    output.push(b'\n');
    Ok(output)
}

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

/// A command ready to go: what is run, what it is fed, and whether it opens a draft, whose answer is read.
pub(super) type Ready = (String, Vec<u8>, bool);

const IMAGES: &str = "content://media/external/images/media";
const TYPE: &str = r#"while IFS= read -r line; do input text "$line" || exit 1; done"#;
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

    /// The command and the check after it that the phone is still the one bound.
    pub async fn act(
        &self,
        binding: &Binding,
        size: Size,
        operation: Operation,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<()> {
        let ready = self
            .ready(binding, size, operation, pause, pause_epoch)
            .await?;
        self.go(binding, ready).await?;
        self.verify(binding).await
    }

    /// The command of an operation and what it is fed; `true`: it opens a draft, and what it prints is read.
    async fn command(
        &self,
        binding: &Binding,
        size: Size,
        operation: Operation,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<Ready> {
        let mut input = Vec::new();
        let command = match operation {
            Operation::Tap { x, y } if inside(size, x, y) => format!("input tap {x} {y}"),
            Operation::Swipe {
                x,
                y,
                to_x,
                to_y,
                ms,
            } if inside(size, x, y) && inside(size, to_x, to_y) && (1..=1000).contains(&ms) => {
                format!("input swipe {x} {y} {to_x} {to_y} {ms}")
            }
            Operation::Key { key: Key::Home } => "input keyevent KEYCODE_HOME".to_owned(),
            Operation::Key { key: Key::Back } => "input keyevent KEYCODE_BACK".to_owned(),
            Operation::Text { text } => {
                input = phone_text(&text)?;
                TYPE.to_owned()
            }
            Operation::Draft { text, photo } => {
                return self.draft(binding, text, photo, pause, pause_epoch).await;
            }
            _ => return Err(Error::Invalid),
        };
        Ok((command, input, false))
    }

    /// The draft the owner opens; its photo is copied to the phone first.
    async fn draft(
        &self,
        binding: &Binding,
        text: String,
        photo: Option<String>,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<Ready> {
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
        Ok((command, text.into_bytes(), true))
    }

    /// The command, made after every check that comes before it, and not yet sent: `go` is said right after.
    pub async fn ready(
        &self,
        binding: &Binding,
        size: Size,
        operation: Operation,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<Ready> {
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.verify(binding).await?;
        let t = binding.device.transport;
        let pointer = matches!(operation, Operation::Tap { .. } | Operation::Swipe { .. });
        let (command, input, start) = self
            .command(binding, size, operation, pause, pause_epoch)
            .await?;
        if pointer {
            if pause.paused_since(pause_epoch) {
                return Err(Error::Gone);
            }
            if dimensions(&self.image(t).await?)? != size {
                return Err(Error::Stale);
            }
        }
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.verify(binding).await?;
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        Ok((command, input, start))
    }

    /// The one command that `ready` made, sent to the phone.
    pub async fn go(&self, binding: &Binding, (command, input, start): Ready) -> Result<()> {
        let result = self.shell(binding.device.transport, &command, &input).await;
        if start {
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
}
