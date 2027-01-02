//! Joining a server: `join <origin> <server> <code> [<fingerprint>] <cpu%> <ram%>`. The line is copied whole from
//! the page of the server. The launcher checks its form, makes the installation with that share of the
//! computer, and gives the rest to the installation itself (`app-server machines join`) on its standard input:
//! the code is seen neither in the arguments, nor in the environment of the container, nor in what the
//! launcher says. What the data mean is the slice's to say.
use crate::docker::Docker;
use crate::limits::Limits;

/// A line of `join`, in the form that was checked.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub origin: String,
    pub server: String,
    pub code: String,
    pub fingerprint: Option<String>,
    pub cpu_pct: u8,
    pub ram_pct: u8,
}

const USAGE: &str = "Usage: join <origin> <server> <code> [<fingerprint>] <cpu%> <ram%> (copy the line from the page of the server).";

/// A word that has a form the page of the server gives: not empty, no space or control character.
fn plain(what: &str, value: &str) -> Result<String, String> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_graphic()) {
        return Err(format!(
            "The {what} of the line is not as the page of the server gives it."
        ));
    }
    Ok(value.to_owned())
}

/// The id of a server and the fingerprint of its certificate are 64 hexadecimal digits.
fn hex64(what: &str, value: &str) -> Result<String, String> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "The {what} of the line must be 64 hexadecimal digits."
        ));
    }
    Ok(value.to_owned())
}

fn percent(what: &str, value: &str) -> Result<u8, String> {
    value
        .parse::<u8>()
        .map_err(|_| format!("Invalid {what} percentage: {value}"))
}

impl Request {
    /// The share of the computer the line asks for, with the disk the installation has (or the default).
    pub fn limits(&self, disk_gib: u32) -> Limits {
        Limits {
            cpu_pct: self.cpu_pct,
            ram_pct: self.ram_pct,
            disk_gib,
        }
    }

    /// Whether the installation has to be made (or made again) for this line: there is none, or its share is another.
    pub fn differs_from(&self, installed: Option<&Limits>) -> bool {
        installed.is_none_or(|l| l.cpu_pct != self.cpu_pct || l.ram_pct != self.ram_pct)
    }
}

/// Reads the words after `join`.
pub fn parse(words: &[&str]) -> Result<Request, String> {
    let (origin, server, code, fingerprint, cpu, ram) = match words {
        [origin, server, code, cpu, ram] => (origin, server, code, None, cpu, ram),
        [origin, server, code, print, cpu, ram] => (origin, server, code, Some(print), cpu, ram),
        _ => return Err(USAGE.to_owned()),
    };
    let origin = plain("address", origin)?;
    if !origin.starts_with("http://") && !origin.starts_with("https://") {
        return Err("The address of the line must begin with http:// or https://.".to_owned());
    }
    Ok(Request {
        origin,
        server: hex64("server", server)?,
        code: plain("code", code)?,
        fingerprint: fingerprint
            .map(|print| hex64("fingerprint", print))
            .transpose()?,
        cpu_pct: percent("CPU", cpu)?,
        ram_pct: percent("memory", ram)?,
    })
}

/// What the installation reads on its standard input.
pub fn payload(request: &Request) -> String {
    serde_json::json!({
        "origin": request.origin,
        "server": request.server,
        "code": request.code,
        "fingerprint": request.fingerprint,
    })
    .to_string()
}

/// The first line the installation said, unless it is empty or has the code in it.
fn first_line(stderr: &[u8], code: &str) -> String {
    let said = String::from_utf8_lossy(stderr);
    let line = said.lines().next().unwrap_or_default().trim();
    if line.is_empty() || line.contains(code) {
        "The installation refused the join.".to_owned()
    } else {
        line.to_owned()
    }
}

/// Makes the installation with the share of the computer (`share`), and only then gives the data to it.
/// A refusal of the installation is shown by the first line it says, which has no code in it.
pub fn run(
    d: &dyn Docker,
    container: &str,
    request: &Request,
    share: &mut dyn FnMut() -> crate::Result<()>,
) -> crate::Result<()> {
    share()?;
    let input = payload(request);
    let args = [
        "exec",
        "-i",
        container,
        "/app/app-server",
        "machines",
        "join",
    ];
    let out = d
        .run_with_input(&args, input.as_bytes())
        .map_err(|e| format!("Cannot run Docker: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(69) => Err("This version of Hornhoof cannot join a server.".to_owned()),
        _ => Err(first_line(&out.stderr, &request.code)),
    }
}

#[cfg(all(test, unix))]
#[path = "join_tests.rs"]
mod tests;
