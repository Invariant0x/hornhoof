//! Pure rules of an attachment: which conversation, which id, which type (by the bytes, never by
//! the name or the declared MIME), which name, which part of the file a range asks for.

/// Largest attachment, in bytes (50 MiB).
pub(crate) const MAX_BYTES: usize = 50 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 120;
const MAX_PARTY_LEN: usize = 64;

/// A conversation an attachment belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Thread {
    Direct(String),
    Group(String),
    /// A meeting of the team-log: its scope, `project` or `task/<id>`.
    Meeting(String),
}

impl Thread {
    /// `direct:<agentId>`, `group:<departmentId>` or `meeting:<scope>`; ids are letters, digits, `-` and `_`.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let (kind, id) = raw.split_once(':')?;
        if kind == "meeting" {
            return meeting_scope(id).then(|| Self::Meeting(id.to_owned()));
        }
        let ok = !id.is_empty()
            && id.len() <= MAX_PARTY_LEN
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !ok {
            return None;
        }
        match kind {
            "direct" => Some(Self::Direct(id.to_owned())),
            "group" => Some(Self::Group(id.to_owned())),
            _ => None,
        }
    }

    /// The folder of this conversation inside the slice's storage.
    pub(crate) fn folder(&self) -> String {
        match self {
            Self::Direct(id) => format!("message-media/direct-{id}"),
            Self::Group(id) => format!("message-media/group-{id}"),
            Self::Meeting(scope) => format!("message-media/meeting-{}", scope.replace('/', "-")),
        }
    }

    /// The conversation a folder of the storage belongs to (the inverse of `folder`).
    pub(crate) fn from_folder(name: &str) -> Option<Self> {
        let (kind, id) = name.split_once('-')?;
        if kind != "meeting" {
            return Self::parse(&format!("{kind}:{id}"));
        }
        let scope = match id.strip_prefix("task-") {
            Some(rest) => format!("task/{rest}"),
            None => id.to_owned(),
        };
        Self::parse(&format!("meeting:{scope}"))
    }

    /// A group or a meeting: the conversations several agents may be in.
    pub(crate) fn is_room(&self) -> bool {
        !matches!(self, Self::Direct(_))
    }

    pub(crate) fn key(&self) -> String {
        match self {
            Self::Direct(id) => format!("direct:{id}"),
            Self::Group(id) => format!("group:{id}"),
            Self::Meeting(scope) => format!("meeting:{scope}"),
        }
    }
}

/// The scope of a meeting: `project`, or `task/<id>` with an id of letters, digits, `-` and `_`.
fn meeting_scope(scope: &str) -> bool {
    scope == "project"
        || scope.strip_prefix("task/").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= MAX_PARTY_LEN
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// A server-issued id: exactly 32 lowercase hex characters.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn new_id() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// How a browser may show the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Image,
    Audio,
    Video,
    /// Documents, text and code: always downloaded, never rendered.
    Document,
}

impl Kind {
    pub(crate) fn of(mime: &str) -> Self {
        match mime.split('/').next() {
            Some("image") => Self::Image,
            Some("audio") => Self::Audio,
            Some("video") => Self::Video,
            _ => Self::Document,
        }
    }
    pub(crate) fn inline(self) -> bool {
        !matches!(self, Self::Document)
    }
}

/// The type of the file, from its first bytes; `declared` (the browser's MIME) only chooses
/// between audio and video for containers that carry either. Any file is taken: what is not
/// known here is `application/octet-stream`, which is only ever downloaded.
pub(crate) fn sniff(bytes: &[u8], declared: &str, name: &str) -> &'static str {
    const OTHER: &str = "application/octet-stream";
    let audio_declared = declared.trim().to_ascii_lowercase().starts_with("audio/");
    let starts = |sig: &[u8]| bytes.starts_with(sig);
    if starts(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if starts(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 12 && starts(b"RIFF") {
        return match &bytes[8..12] {
            b"WEBP" => "image/webp",
            b"WAVE" => "audio/wav",
            _ => OTHER,
        };
    }
    if starts(b"OggS") {
        return "audio/ogg";
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return if audio_declared {
            "audio/webm"
        } else {
            "video/webm"
        };
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return match &bytes[8..12] {
            b"qt  " => "video/quicktime",
            b"M4A " | b"M4B " | b"M4P " => "audio/mp4",
            // Pictures in the same container (HEIC, AVIF) and 3GPP are not played here.
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1"
            | b"avif" | b"avis" => OTHER,
            brand if brand.starts_with(b"3g") => OTHER,
            _ if audio_declared => "audio/mp4",
            _ => "video/mp4",
        };
    }
    // An older QuickTime movie starts with an atom of its own instead of `ftyp`.
    if bytes.len() >= 8 && matches!(&bytes[4..8], b"moov" | b"mdat" | b"wide" | b"pnot") {
        return "video/quicktime";
    }
    if starts(b"ID3") || mpeg_frames(bytes) {
        return "audio/mpeg";
    }
    if starts(b"%PDF-") {
        return "application/pdf";
    }
    // Text and code: UTF-8 without NUL. Shown as text, downloaded, never rendered.
    if !bytes.is_empty() && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        return match ext.as_deref() {
            Some("md" | "markdown") => "text/markdown",
            Some("csv") => "text/csv",
            Some("json") => "application/json",
            _ => "text/plain",
        };
    }
    OTHER
}

/// The length of the MPEG audio Layer III frame whose header starts `b`, if it is one.
fn mpeg_frame(b: &[u8]) -> Option<usize> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (b[1] >> 3) & 3; // 0: 2.5, 2: 2, 3: 1, 1: reserved
    let layer = (b[1] >> 1) & 3; // 1: Layer III
    let bitrate = usize::from(b[2] >> 4);
    let rate = usize::from((b[2] >> 2) & 3);
    if version == 1 || layer != 1 || bitrate == 0 || bitrate == 15 || rate == 3 {
        return None;
    }
    const V1: [usize; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const V2: [usize; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let (kbps, hz, factor) = match version {
        3 => (V1[bitrate], [44100, 48000, 32000][rate], 144),
        2 => (V2[bitrate], [22050, 24000, 16000][rate], 72),
        _ => (V2[bitrate], [11025, 12000, 8000][rate], 72),
    };
    let padding = usize::from((b[2] >> 1) & 1);
    Some(factor * kbps * 1000 / hz + padding)
}

/// An MP3 without an ID3 tag: at least two valid frames in a row from the first byte.
fn mpeg_frames(bytes: &[u8]) -> bool {
    let Some(first) = mpeg_frame(bytes) else {
        return false;
    };
    bytes.get(first..).and_then(mpeg_frame).is_some()
}

/// The name a person sees: the last path part, no control characters, at most 120 characters with
/// its extension kept: the computer it is saved on opens it by that.
pub(crate) fn clean_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '<' | '>' | '|' | '*' | '?' | ':'))
        .collect();
    let cleaned = if cleaned.chars().count() > MAX_NAME_CHARS {
        let extension = cleaned.rfind('.').map_or("", |dot| &cleaned[dot..]);
        let room = MAX_NAME_CHARS.saturating_sub(extension.chars().count());
        let start: String = cleaned.chars().take(room).collect();
        (start + extension).chars().take(MAX_NAME_CHARS).collect()
    } else {
        cleaned
    };
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    if trimmed.is_empty() {
        "file".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Percent-decodes `X-File-Name`; an invalid encoding gives `None`.
pub(crate) fn decode_name(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `Content-Disposition` with an ASCII fallback and the RFC 5987 UTF-8 name.
pub(crate) fn disposition(kind: Kind, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let how = if kind.inline() {
        "inline"
    } else {
        "attachment"
    };
    format!("{how}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// One byte range `start..=end` of a file of `len` bytes, from a `Range` header.
/// `Ok(None)`: no usable range (serve the whole file); `Err(())`: unsatisfiable (416).
pub(crate) fn range(header: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several ranges: the first one (a single part, never multipart).
    let first = spec.split(',').next().unwrap_or("").trim();
    let Some((a, b)) = first.split_once('-') else {
        return Ok(None);
    };
    let (a, b) = (a.trim(), b.trim());
    let number = |t: &str| {
        (!t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()))
            .then(|| t.parse::<u64>().ok())
            .flatten()
    };
    // RFC 9110: a range that does not parse is ignored and the whole file is sent.
    let (start, end) = match (number(a), number(b)) {
        (None, Some(n)) if a.is_empty() => {
            if n == 0 || len == 0 {
                return Err(());
            }
            (len.saturating_sub(n), len - 1)
        }
        (Some(start), None) if b.is_empty() => (start, u64::MAX),
        (Some(start), Some(end)) if start <= end => (start, end),
        _ => return Ok(None),
    };
    if start >= len {
        return Err(());
    }
    Ok(Some((start, end.min(len - 1))))
}
