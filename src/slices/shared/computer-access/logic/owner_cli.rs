//! `app-server access <wanted|serve>`, run by the launcher by `docker exec` in a process beside the server
//! (`contract/helper.json`).
use super::{helper::ADDRESS, hub::Hub, read_book};
use app_platform::facts::{OwnerCommand, ReadOwner};
use std::{
    io::{Read, Write},
    net::{Shutdown, TcpStream},
};

pub const COMMAND: OwnerCommand = OwnerCommand {
    name: "access",
    subcommands: &["wanted", "serve"],
    run,
};

fn run(
    sub: &str,
    _rest: &[String],
    _stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    _owner: ReadOwner,
) -> i32 {
    let Ok(own) = super::super::resources().dir("own") else {
        eprintln!("access {sub}: the private folder is not available");
        return 73;
    };
    if sub == "wanted" {
        let Some(book) = read_book(&own) else {
            eprintln!("access wanted: the book cannot be read");
            return 73;
        };
        let _ = writeln!(stdout, "{}", Hub::wanted(book.computers.get("")));
        return 0;
    }
    let said = own.read_to_string(ADDRESS).unwrap_or_default();
    let connected = said
        .split_once(' ')
        .and_then(|(address, key)| Some((TcpStream::connect(address).ok()?, key)));
    let Some((mut socket, key)) = connected else {
        eprintln!("access serve: the server does not answer");
        return 69;
    };
    let Ok(mut to_server) = socket.try_clone() else {
        return 69;
    };
    if writeln!(to_server, "{key}").is_err() {
        return 69;
    }
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to_server);
        let _ = to_server.shutdown(Shutdown::Write);
    });
    let mut piece = [0u8; 64 * 1024];
    while let Ok(read @ 1..) = socket.read(&mut piece) {
        if stdout.write_all(&piece[..read]).is_err() || stdout.flush().is_err() {
            break;
        }
    }
    0
}
