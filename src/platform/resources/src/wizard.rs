use std::io::{BufRead, IsTerminal, Write};

use crate::Result;
use crate::docker::HostInfo;
use crate::limits::Limits;

const WIDTH: usize = 64;
const GIB: f64 = 1_073_741_824.0;

const DEFAULT_PROFILE_PCT: u8 = 50;
const DEFAULT_DISK_GIB: u32 = 20;
const MIN_PCT: u32 = 10;
const MAX_PCT: u32 = 100;
const MIN_DISK: u32 = 1;
const MAX_DISK: u32 = 4096;

#[derive(Clone, Copy)]
struct Style {
    color: bool,
}

impl Style {
    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    fn amber(&self, s: &str) -> String {
        self.paint("38;5;214", s)
    }

    fn bold_amber(&self, s: &str) -> String {
        self.paint("1;38;5;214", s)
    }

    fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
}

pub fn choose(host: &HostInfo) -> Result<Limits> {
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut input = stdin.lock();
    let mut out = stdout.lock();
    run(host, &mut input, &mut out, Style { color })
}

fn run<R: BufRead, W: Write>(
    host: &HostInfo,
    input: &mut R,
    out: &mut W,
    st: Style,
) -> Result<Limits> {
    print_header(out, st, host)?;

    let (cpu_pct, ram_pct) = choose_profile(out, input, st)?;
    let disk_gib = choose_disk(out, input, st)?;

    let limits = Limits {
        cpu_pct,
        ram_pct,
        disk_gib,
    };
    limits.validate()?;
    limits.docker_args(host)?;

    print_summary(out, st, host, &limits)?;
    confirm(out, input, st)?;
    Ok(limits)
}

fn put<W: Write>(out: &mut W, text: &str) -> Result<()> {
    out.write_all(text.as_bytes())
        .and_then(|_| out.flush())
        .map_err(|e| format!("Cannot display the prompt: {e}"))
}

fn section(st: Style, title: &str) -> String {
    let head = format!("- {title} ");
    let fill = WIDTH.saturating_sub(head.chars().count());
    st.dim(&format!("{head}{}", "-".repeat(fill)))
}

fn fmt_cpu_amount(value: f64) -> String {
    let s = format!("{value:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let unit = if s == "1" { "core" } else { "cores" };
    format!("{s} {unit}")
}

fn fmt_gib(bytes: f64) -> String {
    format!("{:.1}", bytes / GIB)
}

fn print_header<W: Write>(out: &mut W, st: Style, host: &HostInfo) -> Result<()> {
    let rule = st.dim(&"-".repeat(WIDTH));
    let mut s = format!("\n{rule}\n  {}\n{rule}\n\n", st.bold_amber("HORNHOOF"));
    s.push_str("  Choose how much of Docker to use.\n");
    s.push_str("  Run this installer again to change your limits.\n\n");
    s.push_str(&section(st, "Available in Docker Desktop"));
    s.push_str(&format!(
        "\n\n  CPU      {}\n",
        fmt_cpu_amount(f64::from(host.cpus))
    ));
    s.push_str(&format!(
        "  Memory   {} GiB\n\n",
        fmt_gib(host.memory as f64)
    ));
    s.push_str(&section(st, "Resource profile"));
    s.push_str("\n\n");
    s.push_str(&format!(
        "  {}  Standard      50% of CPU and memory\n",
        st.amber("1")
    ));
    s.push_str(&format!(
        "  {}  High          75% of CPU and memory\n",
        st.amber("2")
    ));
    s.push_str(&format!(
        "  {}  Maximum      100% of CPU and memory\n",
        st.amber("3")
    ));
    s.push_str(&format!(
        "  {}  Custom        Set each limit separately (10-100%)\n\n",
        st.amber("4")
    ));
    s.push_str(&st.dim("  Press Enter for Standard or type n to cancel.\n\n"));
    put(out, &s)
}

fn ask<R: BufRead, W: Write>(
    out: &mut W,
    input: &mut R,
    st: Style,
    prompt: &str,
) -> Result<String> {
    put(out, &format!("  {} {} ", prompt, st.amber(">")))?;
    let mut line = String::new();
    let n = input
        .read_line(&mut line)
        .map_err(|e| format!("Cannot read input: {e}"))?;
    if n == 0 {
        let _ = put(out, "\n");
        return Err("Input closed. Setup cancelled.".to_string());
    }
    let answer = line.trim().to_string();
    let lower = answer.to_lowercase();
    if lower == "n" || lower == "no" {
        return Err("Setup cancelled.".to_string());
    }
    Ok(answer)
}

fn parse_in_range(s: &str, min: u32, max: u32) -> Option<u32> {
    let cleaned = s.trim().trim_end_matches('%').trim();
    cleaned
        .parse::<u32>()
        .ok()
        .filter(|v| *v >= min && *v <= max)
}

fn ask_number<R: BufRead, W: Write>(
    out: &mut W,
    input: &mut R,
    st: Style,
    label: &str,
    default: u32,
    range: (u32, u32),
    unit: &str,
) -> Result<u32> {
    let (min, max) = range;
    loop {
        let prompt = format!("{label} [{default}{unit}]");
        let answer = ask(out, input, st, &prompt)?;
        if answer.is_empty() {
            return Ok(default);
        }
        match parse_in_range(&answer, min, max) {
            Some(v) => return Ok(v),
            None => put(
                out,
                &format!(
                    "  {}\n",
                    st.amber(&format!(
                        "Invalid value. Enter a whole number from {min} to {max}."
                    ))
                ),
            )?,
        }
    }
}

fn choose_profile<R: BufRead, W: Write>(out: &mut W, input: &mut R, st: Style) -> Result<(u8, u8)> {
    loop {
        let answer = ask(out, input, st, "Profile [1]")?;
        match answer.trim_end_matches('%').trim() {
            "" | "1" | "50" => return Ok((50, 50)),
            "2" | "75" => return Ok((75, 75)),
            "3" | "100" => return Ok((100, 100)),
            "4" => {
                put(out, "\n")?;
                let cpu = ask_number(
                    out,
                    input,
                    st,
                    "CPU (10-100%)",
                    u32::from(DEFAULT_PROFILE_PCT),
                    (MIN_PCT, MAX_PCT),
                    "%",
                )?;
                let ram = ask_number(
                    out,
                    input,
                    st,
                    "Memory (10-100%)",
                    u32::from(DEFAULT_PROFILE_PCT),
                    (MIN_PCT, MAX_PCT),
                    "%",
                )?;
                return Ok((cpu as u8, ram as u8));
            }
            _ => put(
                out,
                &format!(
                    "  {}\n",
                    st.amber("Invalid choice. Enter 1-4, 50%, 75% or 100%.")
                ),
            )?,
        }
    }
}

fn choose_disk<R: BufRead, W: Write>(out: &mut W, input: &mut R, st: Style) -> Result<u32> {
    let mut s = String::new();
    s.push('\n');
    s.push_str(&section(st, "Disk quota"));
    s.push_str("\n\n  App data uses space as needed, up to your limit.\n");
    s.push_str("  Managed app quota covers data and private volumes; Docker stores images and host backups separately.\n\n");
    ask_number(
        out,
        input,
        st,
        "App data in GiB (1-4096)",
        DEFAULT_DISK_GIB,
        (MIN_DISK, MAX_DISK),
        " GiB",
    )
}

fn print_summary<W: Write>(out: &mut W, st: Style, host: &HostInfo, limits: &Limits) -> Result<()> {
    let cpu = host.cpus as f64 * f64::from(limits.cpu_pct) / 100.0;
    let ram = host.memory as f64 * f64::from(limits.ram_pct) / 100.0;

    let mut s = String::new();
    s.push('\n');
    s.push_str(&section(st, "Review your limits"));
    s.push_str("\n\n");
    s.push_str(&format!(
        "  {:<11} {} of {}   {}\n",
        "CPU",
        st.amber(&fmt_cpu_amount(cpu)),
        fmt_cpu_amount(f64::from(host.cpus)),
        st.dim(&format!("({}% of Docker)", limits.cpu_pct))
    ));
    s.push_str(&format!(
        "  {:<11} {} of {} GiB   {}\n",
        "Memory",
        st.amber(&format!("{} GiB", fmt_gib(ram))),
        fmt_gib(host.memory as f64),
        st.dim(&format!("({}% of Docker)", limits.ram_pct))
    ));
    s.push_str(&format!(
        "  {:<11} {}   {}\n",
        "App data",
        st.amber(&format!("{} GiB", limits.disk_gib)),
        st.dim("(grows as needed)")
    ));
    s.push('\n');
    s.push_str(&st.dim(&"-".repeat(WIDTH)));
    s.push_str("\n\n");
    put(out, &s)
}

fn confirm<R: BufRead, W: Write>(out: &mut W, input: &mut R, st: Style) -> Result<()> {
    loop {
        let answer = ask(out, input, st, "Install Hornhoof? [Y/n]")?;
        match answer.to_lowercase().as_str() {
            "" | "y" | "yes" => {
                put(out, "\n")?;
                return Ok(());
            }
            _ => put(
                out,
                &format!(
                    "  {}\n",
                    st.amber("Press Enter to install or type n to cancel.")
                ),
            )?,
        }
    }
}
#[cfg(test)]
#[path = "wizard_tests.rs"]
mod tests;
