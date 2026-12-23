//! What an agent may ask of a phone besides input: to open a web address in the phone's browser and to start an app by
//! its package (V1 phones.ts:25-31, adb.ts:336-342). The address and the component never enter a command line: they go to
//! the phone on stdin and the command is a constant, so nothing in them is ever read as shell. The panel of a person has
//! neither verb; they are the agent's only.
use super::{
    Error, Result,
    adb::{Adb, Binding},
    registry::CHROME,
    session::PauseGate,
};

/// An address is opened in the browser of V1, which is also the item of the list that allows it.
const OPEN_URL: &str = r#"body=$(cat) || exit 1; am start -a android.intent.action.VIEW -d "$body" -p com.android.chrome"#;
const RESOLVE: &str = r#"pkg=$(cat) || exit 1; cmd package resolve-activity --brief -c android.intent.category.LAUNCHER "$pkg""#;
const START: &str = r#"body=$(cat) || exit 1; am start -n "$body""#;
const PACKAGE_MAX: usize = 200;
const ADDRESS_MAX: usize = 2048;

/// A launch ready to go: the constant command and what it is fed.
pub(super) type Start = (&'static str, String);

/// What an agent asks to have opened, once it has been checked by the rules below.
pub(super) enum Launch {
    App { package: String },
    Url { url: String },
}
impl Launch {
    /// The package of the list that allows it: the app itself, or the browser for an address.
    pub fn needs(&self) -> &str {
        match self {
            Self::App { package } => package,
            Self::Url { .. } => CHROME,
        }
    }
}

/// Whether `name` is a package of the rules of V1: at most 200 bytes, dotted words (two at least) that begin with a letter
/// and have letters, digits and underscores.
pub(super) fn package(name: &str) -> bool {
    let word = |part: &str| {
        let mut chars = part.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    name.len() <= PACKAGE_MAX && name.split('.').count() >= 2 && name.split('.').all(word)
}

/// Whether `text` is an address of the rules of V1, read narrowly: at most 2048 bytes, no space, control byte, DEL or
/// backslash; `http://` or `https://` (any case); a host; no `@` before the first `/`, `?` or `#`; a port, if any, of
/// digits. Nothing is normalised: what is checked is what goes to the phone.
pub(super) fn address(text: &str) -> bool {
    if text.len() > ADDRESS_MAX || text.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\') {
        return false;
    }
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &text[8..]
    } else if lower.starts_with("http://") {
        &text[7..]
    } else {
        return false;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    authority(&rest[..end])
}
/// The part between `//` and the first `/`, `?` or `#`: a host, and a port of digits if there is one; no `@`.
fn authority(text: &str) -> bool {
    if text.contains('@') {
        return false;
    }
    let (host, port) = if let Some(inside) = text.strip_prefix('[') {
        let Some((host, after)) = inside.split_once(']') else {
            return false;
        };
        match (after, after.strip_prefix(':')) {
            ("", _) => (host, None),
            (_, Some(port)) => (host, Some(port)),
            _ => return false,
        }
    } else {
        match text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        }
    };
    let digits = |p: &str| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    let host_ok = !host.is_empty() && (text.starts_with('[') || !host.contains(['[', ']']));
    host_ok && port.is_none_or(digits)
}

/// The component the launcher of `package` starts, from the last line of what `cmd package resolve-activity --brief`
/// answered: `package/Class` of that very package, with a class of letters, digits, dots and underscores.
pub(super) fn component(output: &str, package: &str) -> Result<String> {
    let line = output.trim().lines().next_back().unwrap_or("").trim();
    let (owner, class) = line.split_once('/').ok_or(Error::App)?;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let named = owner.starts_with(|c: char| c.is_ascii_alphabetic()) && owner.chars().all(word);
    let classed = !class.is_empty() && class.chars().all(word);
    (named && classed && owner == package)
        .then(|| line.to_owned())
        .ok_or(Error::App)
}
/// `am start` returns 0 even when it started nothing: whether what it printed says it did not (a line of `Error`).
pub(super) fn started(output: &str) -> Result<()> {
    match output.lines().any(|line| line.trim().starts_with("Error")) {
        true => Err(Error::App),
        false => Ok(()),
    }
}

impl Adb {
    /// Everything before the one launch on the phone `binding` names, as the agent asked: an address for the browser, or
    /// the component the launcher of an app resolves to. Nothing is started yet: `start` is said right after.
    pub async fn ready_to_launch(
        &self,
        binding: &Binding,
        launch: Launch,
        pause: &PauseGate,
        pause_epoch: u64,
    ) -> Result<Start> {
        let t = binding.device.transport;
        self.verify(binding).await?;
        let (command, input) = match launch {
            Launch::Url { url } => (OPEN_URL, url),
            Launch::App { package } => {
                let said = self.shell(t, RESOLVE, package.as_bytes()).await?;
                (START, component(&said, &package)?)
            }
        };
        if pause.paused_since(pause_epoch) {
            return Err(Error::Gone);
        }
        self.verify(binding).await?;
        Ok((command, input))
    }

    /// The one start that `ready_to_launch` made. What `am start` printed is read, since its exit status says nothing.
    pub async fn start(&self, binding: &Binding, (command, input): Start) -> Result<()> {
        let t = binding.device.transport;
        started(&self.shell(t, command, input.as_bytes()).await?)?;
        // The command has gone: a check that fails now does not say what became of it.
        self.verify(binding).await.map_err(|_| Error::Delivered)
    }
}
