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
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hubba_core::window;

use crate::tray::{Request, RequestSender};

const HELLO: &str = "hubba show";

/// The answer of a window that is on its way out. An older hubba takes it for "not hubba".
const QUITTING: &str = "quitting";
static IS_QUITTING: AtomicBool = AtomicBool::new(false);

/// This window is closing for good: later starts must not count on it any more. Closing can
/// take a second or two, and one who opened hubba again meanwhile saw the old window blink
/// and vanish (T-223).
pub fn quitting() {
    IS_QUITTING.store(true, Ordering::Relaxed);
}

pub enum Claim {
    /// This is the only window: keep the listener and pass it to [`listen`]. `None` if
    /// listening failed (very unlikely); the window still opens.
    Mine(Option<TcpListener>),
    /// Another window was running and has been asked to show itself.
    Shown,
}

pub fn claim(data_dir: &Path) -> Claim {
    let file = window::port_file(data_dir);
    if let Some(port) = window::port(data_dir) {
        match ask(port, Request::Show).as_deref() {
            Some("ok") => return Claim::Shown,
            // Let it finish: it still has the data files and the network port.
            Some(QUITTING) => {
                let until = Instant::now() + Duration::from_secs(5);
                while window::is_open(data_dir) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            _ => {}
        }
    }
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else {
        return Claim::Mine(None);
    };
    if let Ok(addr) = listener.local_addr() {
        let _ = std::fs::create_dir_all(data_dir);
        let tmp = file.with_extension("port.tmp");
        if std::fs::write(&tmp, addr.port().to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
    Claim::Mine(Some(listener))
}

/// Send a request to the running window. `false` if no hubba window is running.
pub fn send(data_dir: &Path, r: Request) -> bool {
    window::port(data_dir).is_some_and(|port| ask(port, r).as_deref() == Some("ok"))
}

fn line_for(r: Request) -> &'static str {
    match r {
        Request::Show => HELLO,
        Request::Hide => "hubba hide",
        Request::Quit => "hubba quit",
    }
}

/// Its answer; `None` if nobody listens there.
fn ask(port: u16, r: Request) -> Option<String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    writeln!(s, "{}", line_for(r)).ok()?;
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).ok()?;
    Some(reply.trim().to_owned())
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
                    if IS_QUITTING.load(Ordering::Relaxed) {
                        let _ = writeln!(s, "{QUITTING}");
                        continue;
                    }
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

    /// The new start waits until the old window is gone, then opens its own.
    #[test]
    fn a_closing_window_is_not_shown_again() {
        let dir = std::env::temp_dir().join(format!("hubba-closing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = old.local_addr().unwrap().port();
        std::fs::write(window::port_file(&dir), port.to_string()).unwrap();
        let closes = std::thread::spawn(move || {
            let (mut s, _) = old.accept().unwrap();
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            writeln!(s, "{QUITTING}").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            Instant::now()
        });
        assert!(matches!(claim(&dir), Claim::Mine(Some(_))));
        assert!(Instant::now() >= closes.join().unwrap());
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
        std::fs::write(window::port_file(&dir), port.to_string()).unwrap();
        assert!(matches!(claim(&dir), Claim::Mine(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
