//! One hubba window per data folder.
//!
//! Now that closing the window can leave hubba running in the tray, starting `hubba` again
//! (from the Start menu, say) should bring that window back instead of opening a second
//! copy that would fight the first over the network port and the data files.
//!
//! The running window listens on a local port (127.0.0.1 only) and writes the port number
//! to `<data>/window.port`. A new start connects there, says `hubba show`, and exits once
//! the window answers `ok`. Anything else (no file, nobody listening, a stranger on the
//! port) means no hubba window is running, so the new start opens one.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use crate::tray::{Request, RequestSender};

const PORT_FILE: &str = "window.port";
const HELLO: &str = "hubba show";

pub enum Claim {
    /// This is the only window: keep the listener and pass it to [`listen`]. `None` if
    /// listening failed (very unlikely); the window still opens.
    Mine(Option<TcpListener>),
    /// Another window was running and has been asked to show itself.
    Shown,
}

pub fn claim(data_dir: &Path) -> Claim {
    let file = data_dir.join(PORT_FILE);
    if let Some(port) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
    {
        if ask(port, Request::Show) {
            return Claim::Shown;
        }
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
        Ok(l) => l,
        Err(_) => return Claim::Mine(None),
    };
    if let Ok(addr) = listener.local_addr() {
        let _ = std::fs::create_dir_all(data_dir);
        let tmp = data_dir.join(format!("{PORT_FILE}.tmp"));
        if std::fs::write(&tmp, addr.port().to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
    Claim::Mine(Some(listener))
}

/// Send a request to the running window. `false` if no hubba window is running.
pub fn send(data_dir: &Path, r: Request) -> bool {
    std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .is_some_and(|port| ask(port, r))
}

/// Is a hubba window listening for this data folder? (Only connects, asks nothing.)
pub fn is_running(data_dir: &Path) -> bool {
    std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .is_some_and(|port| {
            let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
        })
}

fn line_for(r: Request) -> &'static str {
    match r {
        Request::Show => HELLO,
        Request::Hide => "hubba hide",
        Request::Quit => "hubba quit",
    }
}

fn ask(port: u16, r: Request) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    if writeln!(s, "{}", line_for(r)).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Answer `hubba show` from later starts (and `hide` / `quit` from agents via `hubba mcp`),
/// on a background thread, for as long as the app runs.
pub fn listen(listener: TcpListener, requests: RequestSender) {
    let _ = std::thread::Builder::new()
        .name("hubba-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
                    continue;
                };
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let r = [Request::Show, Request::Hide, Request::Quit]
                    .into_iter()
                    .find(|r| line.trim() == line_for(*r));
                if let Some(r) = r {
                    let mut s = stream;
                    let _ = writeln!(s, "ok");
                    requests.send(r);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::Requests;

    #[test]
    fn second_start_shows_the_first_window() {
        let dir = std::env::temp_dir().join(format!("hubba-instance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let Claim::Mine(Some(listener)) = claim(&dir) else {
            panic!("the first start must open a window");
        };
        let requests = Requests::new(eframe::egui::Context::default());
        listen(listener, requests.sender());

        assert!(matches!(claim(&dir), Claim::Shown));
        let mut got = None;
        for _ in 0..50 {
            got = requests.poll();
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got, Some(Request::Show));

        // Agents can hide the window too.
        assert!(send(&dir, Request::Hide));
        let mut got = None;
        for _ in 0..50 {
            got = requests.poll();
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got, Some(Request::Hide));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_port_file_is_ignored() {
        let dir = std::env::temp_dir().join(format!("hubba-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A port nobody listens on (bind, read the port, close).
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(dir.join(PORT_FILE), port.to_string()).unwrap();
        assert!(matches!(claim(&dir), Claim::Mine(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
