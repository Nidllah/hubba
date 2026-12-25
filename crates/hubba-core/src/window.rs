//! Is there a hubba window for this data folder? For `hubba mcp`, which may ask it for
//! things. The window listens on a local port and writes its number to `<data>/window.port`.

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn port_file(data_dir: &Path) -> PathBuf {
    data_dir.join("window.port")
}

/// The port the last window listened on, or still does.
pub fn port(data_dir: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(port_file(data_dir)).ok()?;
    text.trim().parse().ok()
}

/// Is a window listening? (Only connects, asks nothing.)
pub fn is_open(data_dir: &Path) -> bool {
    port(data_dir).is_some_and(|port| {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
    })
}

/// There was a window, and nobody listens where it did. After a crash nothing else tells:
/// what it wrote to say that it runs is still there.
pub fn is_gone(data_dir: &Path) -> bool {
    port(data_dir).is_some() && !is_open(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_window_that_crashed() {
        let dir = std::env::temp_dir().join(format!("hubba-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_open(&dir) && !is_gone(&dir), "never had one");
        let window = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = window.local_addr().unwrap().port();
        std::fs::write(port_file(&dir), port.to_string()).unwrap();
        assert!(is_open(&dir) && !is_gone(&dir));
        drop(window);
        assert!(!is_open(&dir) && is_gone(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
