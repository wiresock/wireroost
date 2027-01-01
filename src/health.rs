//! `wireroost health`: asks a running server whether it works (`GET /health`)
//! and answers with the exit code. For a monitor on the machine of the server
//! and for the `HEALTHCHECK` of the container image, which has no curl.
//!
//! One request over plain HTTP, written here by hand: the server needs no
//! HTTP client for anything else. There is no TLS in it, so it asks the
//! server itself, not a proxy in front of it.

use crate::names::{COMMAND, PRODUCT};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// How long the command takes at most, once the address is known: a little
/// more than the server gives its database, and less than the `--timeout` of
/// the `HEALTHCHECK`, which would end it without a word.
pub const LIMIT: Duration = Duration::from_secs(4);

/// The longest answer that is read: that of the server has under 100 bytes.
const MAX_ANSWER: u64 = 16 * 1024;

/// Where the server is asked.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// `HOST:PORT`, as it is looked up.
    address: String,
    /// The address for people and for the `Host` header.
    host: String,
}

impl Target {
    /// The address of `--url`, checked with `setup::checked_url` before.
    pub fn of_url(url: &str) -> Result<Target, String> {
        let Some(host) = url.strip_prefix("http://") else {
            return Err(format!(
                "--url: {COMMAND} health speaks plain HTTP only: give the address the server \
                 itself listens on, such as http://127.0.0.1:8080, or ask through HTTPS with \
                 curl -fsS {url}/health"
            ));
        };
        // A colon after the brackets of an IPv6 address, if it has them.
        let has_port = host.rsplit(']').next().is_some_and(|h| h.contains(':'));
        Ok(Target {
            address: if has_port {
                host.to_owned()
            } else {
                format!("{host}:80")
            },
            host: host.to_owned(),
        })
    }

    /// The address `listen` of the configuration names.
    pub fn of_listen(listen: &str) -> Target {
        Target {
            address: listen.to_owned(),
            host: listen.to_owned(),
        }
    }

    /// The addresses to try. A server that listens on every address is asked
    /// on the loopback one.
    fn addresses(&self) -> Result<Vec<SocketAddr>, String> {
        let found = self
            .address
            .to_socket_addrs()
            .map_err(|e| format!("could not look up {}: {e}", self.host))?;
        let addresses: Vec<SocketAddr> = found
            .map(|mut a| {
                if a.ip().is_unspecified() {
                    a.set_ip(match a.ip() {
                        IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                        IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
                    });
                }
                a
            })
            .collect();
        if addresses.is_empty() {
            return Err(format!("{} has no address", self.host));
        }
        Ok(addresses)
    }
}

/// Asks the server. The line to print when it works, or what is wrong.
pub fn ask(target: &Target, limit: Duration) -> Result<String, String> {
    let host = &target.host;
    let deadline = Instant::now() + limit;
    let mut failed = String::new();
    for address in target.addresses()? {
        match exchange(address, host, deadline) {
            Ok(answer) => return read_answer(host, &answer),
            Err(e) => failed = e.to_string(),
        }
    }
    Err(format!("no answer from {host}: {failed}"))
}

/// The time that is left, as the limit for the next step: never zero, which
/// the sockets do not take.
fn left(deadline: Instant) -> std::io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "it did not answer in time",
        ));
    }
    Ok(left)
}

/// One request and its whole answer. HTTP/1.0, so that the answer is not sent
/// in chunks and ends with the connection.
fn exchange(address: SocketAddr, host: &str, deadline: Instant) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(&address, left(deadline)?)?;
    stream.set_write_timeout(Some(left(deadline)?))?;
    write!(
        stream,
        "GET /health HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = Vec::new();
    let mut part = [0; 4096];
    while (answer.len() as u64) < MAX_ANSWER {
        // Set anew for every piece: a server that sends a byte now and then
        // does not hold the command.
        stream.set_read_timeout(Some(left(deadline)?))?;
        match stream.read(&mut part) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // What the system calls it when the time of a read is over.
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                left(deadline)?;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(answer)
}

/// What the answer says. Any web server can answer `200`, so the body has to
/// be that of this one.
fn read_answer(host: &str, answer: &[u8]) -> Result<String, String> {
    let not_ours = || format!("what answers at {host} is not a {PRODUCT} server with GET /health");
    let answer = String::from_utf8_lossy(answer);
    let (head, body) = answer.split_once("\r\n\r\n").ok_or_else(not_ours)?;
    let code = head
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.split(' ').nth(1))
        .and_then(|code| code.trim().parse::<u16>().ok())
        .ok_or_else(not_ours)?;
    let body: serde_json::Value = serde_json::from_str(body).map_err(|_| not_ours())?;
    // Printed on a terminal: words of this server have no other characters.
    let word = |name: &str| -> Option<&str> {
        body[name].as_str().filter(|w| {
            !w.is_empty()
                && w.len() <= 32
                && w.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        })
    };
    let (Some(status), Some(version), Some(disk)) = (word("status"), word("version"), word("disk"))
    else {
        return Err(not_ours());
    };
    if code != 200 || status != "ok" {
        return Err(format!(
            "the server at {host} does not work: HTTP {code}, status {status} (its database does \
             not answer; its log says why), version {version}, disk {disk}"
        ));
    }
    Ok(format!(
        "{PRODUCT} {version} at {host} works, disk {disk}\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A server that gives one answer, or none.
    fn stand_in(answer: Option<&'static str>) -> (Target, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            let mut part = [0; 1024];
            while !asked.ends_with(b"\r\n\r\n") {
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0);
                asked.extend_from_slice(&part[..n]);
            }
            match answer {
                Some(answer) => stream.write_all(answer.as_bytes()).unwrap(),
                // Until the other side gives up.
                None => assert_eq!(stream.read(&mut part).unwrap(), 0),
            }
            String::from_utf8(asked).unwrap()
        });
        // Every address of the machine, as `listen` has it by default.
        (Target::of_listen(&format!("0.0.0.0:{port}")), thread)
    }

    fn asked(answer: &'static str) -> Result<String, String> {
        let (target, server) = stand_in(Some(answer));
        let said = ask(&target, LIMIT);
        let request = server.join().unwrap();
        assert!(
            request.starts_with("GET /health HTTP/1.0\r\nHost: "),
            "{request}"
        );
        said
    }

    #[test]
    fn answers_are_told_apart() {
        let said = asked(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n\
             {\"disk\":\"low\",\"schema\":2,\"status\":\"ok\",\"version\":\"1.2.3-rc.1\"}",
        )
        .unwrap();
        assert!(
            said.starts_with(&format!("{PRODUCT} 1.2.3-rc.1 at 0.0.0.0:")),
            "{said}"
        );
        assert!(said.ends_with(" works, disk low\n"), "{said}");
        let said = asked(
            "HTTP/1.1 503 Service Unavailable\r\n\r\n\
             {\"disk\":\"ok\",\"schema\":2,\"status\":\"unavailable\",\"version\":\"1.2.3\"}",
        )
        .unwrap_err();
        assert!(
            said.contains("does not work: HTTP 503, status unavailable"),
            "{said}"
        );
        for other in [
            "HTTP/1.1 200 OK\r\n\r\n<html>a router</html>",
            "HTTP/1.1 200 OK\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\n\r\n{\"status\":\"ok\",\"version\":\"\\u001b[2J\",\"disk\":\"ok\"}",
            "HTTP/1.1 404 Not Found\r\n\r\n{\"error\":\"not found\"}",
            "SSH-2.0-OpenSSH_9.6\r\n",
            "",
        ] {
            let said = asked(other).unwrap_err();
            assert!(
                said.contains("is not a WireRoost server"),
                "{other}: {said}"
            );
        }
    }

    #[test]
    fn a_server_that_says_nothing_does_not_hold_the_command() {
        let (target, server) = stand_in(None);
        let started = Instant::now();
        let said = ask(&target, Duration::from_millis(200)).unwrap_err();
        assert!(said.contains("it did not answer in time"), "{said}");
        assert!(started.elapsed() < Duration::from_secs(3));
        server.join().unwrap();
        // Nobody listens on a port that was just given back.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
        let target = Target::of_listen(&free.unwrap().to_string());
        let said = ask(&target, LIMIT).unwrap_err();
        assert!(said.starts_with("no answer from 127.0.0.1:"), "{said}");
    }

    #[test]
    fn the_address_comes_from_the_url_or_from_listen() {
        for (url, address) in [
            ("http://roost.local:8080", "roost.local:8080"),
            ("http://roost.local", "roost.local:80"),
            ("http://[::1]:8080", "[::1]:8080"),
            ("http://[::1]", "[::1]:80"),
        ] {
            assert_eq!(Target::of_url(url).unwrap().address, address);
        }
        let said = Target::of_url("https://roost.local").unwrap_err();
        assert!(
            said.contains("curl -fsS https://roost.local/health"),
            "{said}"
        );
        for (listen, first) in [
            ("0.0.0.0:8080", "127.0.0.1:8080"),
            ("[::]:8080", "[::1]:8080"),
            (":::8080", "[::1]:8080"),
            ("192.0.2.10:8080", "192.0.2.10:8080"),
        ] {
            let found = Target::of_listen(listen).addresses().unwrap();
            assert_eq!(found[0].to_string(), first, "{listen}");
        }
    }
}
