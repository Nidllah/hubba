//! Which Ollama is it that answers? A computer can have two, one in Windows and one in
//! WSL (Linux inside Windows). The first one started gets the address, and the other one,
//! with the model, is never heard.

/// Is it a program inside WSL that answers on this port? Windows then has a helper there
/// that passes everything on.
#[cfg(windows)]
pub fn is_in_wsl(port: u16) -> bool {
    windows::program_on(port).is_some_and(|name| name.eq_ignore_ascii_case("wslrelay.exe"))
}

#[cfg(not(windows))]
pub fn is_in_wsl(_port: u16) -> bool {
    false
}

#[cfg(windows)]
mod windows {
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// The file name of the program that listens on this port of this computer.
    pub fn program_on(port: u16) -> Option<String> {
        let listeners = listeners()?;
        let on_port = |row: &&MIB_TCPROW_OWNER_PID| {
            // The port is in network order, in the lowest two bytes.
            let [a, b, ..] = row.dwLocalPort.to_le_bytes();
            u16::from_be_bytes([a, b]) == port
        };
        // One on 127.0.0.1 itself is heard before one on all addresses.
        let local = u32::from_ne_bytes([127, 0, 0, 1]);
        let mut on_port: Vec<_> = listeners.iter().filter(on_port).collect();
        on_port.sort_by_key(|row| row.dwLocalAddr != local);
        name_of(on_port.first()?.dwOwningPid)
    }

    fn listeners() -> Option<Vec<MIB_TCPROW_OWNER_PID>> {
        let mut size = 0;
        // The list can grow between asking for its size and getting it.
        for _ in 0..5 {
            // Whole `u32`s, as the rows need to be placed.
            let mut table = vec![0_u32; (size as usize).div_ceil(4)];
            let to = if table.is_empty() {
                std::ptr::null_mut()
            } else {
                table.as_mut_ptr().cast()
            };
            // SAFETY: `to` has room for `size` bytes, or is null with a size of 0.
            let answer = unsafe {
                GetExtendedTcpTable(
                    to,
                    &raw mut size,
                    0,
                    u32::from(AF_INET),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if answer == NO_ERROR && !table.is_empty() {
                let (count, rows) = table.split_first()?;
                let row = |&[state, address, port, far_address, far_port, process]: &[u32; 6]| {
                    MIB_TCPROW_OWNER_PID {
                        dwState: state,
                        dwLocalAddr: address,
                        dwLocalPort: port,
                        dwRemoteAddr: far_address,
                        dwRemotePort: far_port,
                        dwOwningPid: process,
                    }
                };
                let rows = rows.as_chunks().0.iter();
                return Some(rows.take(*count as usize).map(row).collect());
            }
        }
        None
    }

    fn name_of(process: u32) -> Option<String> {
        let mut path = [0_u16; 1024];
        let mut length = 1024;
        // SAFETY: the handle is closed again, and `path` has room for `length` characters.
        let ok = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            if handle.is_null() {
                return None;
            }
            let ok = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &raw mut length);
            CloseHandle(handle);
            ok
        };
        let path = String::from_utf16_lossy(path.get(..length as usize)?);
        let name = Path::new(&path).file_name()?.to_string_lossy().into_owned();
        (ok != 0).then_some(name)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn finds_the_program_on_a_port() {
            let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = here.local_addr().unwrap().port();
            let me = std::env::current_exe().unwrap();
            let me = me.file_name().unwrap().to_string_lossy().into_owned();
            assert_eq!(super::program_on(port), Some(me));
            assert!(!super::super::is_in_wsl(port));
            drop(here);
            assert_eq!(super::program_on(port), None);
        }
    }
}
