//! Bluetooth receive on Windows: the laptop shows up as a Bluetooth speaker for paired phones
//! (Windows 10 2004+ `AudioPlaybackConnection`, the same API as the open-source
//! AudioPlaybackConnector app, built in here so nothing else needs installing).
//!
//! Windows plays what the phone sends on its default output. Set that to VB-Cable
//! ("CABLE Input") and Kara records "CABLE Output" as a temporary song, through the same gain
//! and the same ASIO stream as the backing tracks. The phone's own audio never reaches the
//! speakers directly, so there is no doubled sound and Kara's volume slider works.
//!
//! macOS cannot be a Bluetooth A2DP sink, so there this module only reports "unsupported"
//! (AirPlay via shairport-sync covers the Mac).

use std::time::Duration;

use crate::core::Shared;

/// The VB-Cable capture endpoint that carries what Windows plays on "CABLE Input".
pub fn is_cable_capture(name: &str) -> bool {
    name.starts_with("CABLE Output")
}

/// VB-Cable's playback endpoint, which should be the Windows default output.
pub fn is_cable_render(name: &str) -> bool {
    name.starts_with("CABLE Input")
}

pub const SUPPORTED: bool = cfg!(windows);

/// Supervises connections: while Bluetooth receive is on, every paired phone that can stream
/// to this PC gets a started connection, so the phone can pick "this PC" as its speaker.
pub fn spawn(core: Shared) {
    if !SUPPORTED {
        return;
    }
    std::thread::spawn(move || {
        let mut conns = imp::Conns::default();
        let mut n = 0u32;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let enabled = core.lock().unwrap().bluetooth.enabled;
            if !enabled {
                if !conns.is_empty() {
                    conns.clear();
                    core.lock().unwrap().bt_update(Vec::new(), None, String::new());
                }
                continue;
            }
            // Look for newly paired phones every ~5 s; check connection state every tick.
            let mut error = String::new();
            if n % 7 == 0 {
                if let Err(e) = conns.refresh() {
                    error = e;
                }
            }
            n = n.wrapping_add(1);
            let names = conns.names();
            let connected = conns.connected();
            let mut c = core.lock().unwrap();
            let err = if error.is_empty() && names.is_empty() {
                "還沒有配對的手機：Windows「設定 → 藍牙與裝置 → 新增裝置」配對手機後，這裡會自動出現".to_string()
            } else {
                error
            };
            c.bt_update(names, connected, err);
        }
    });
}

#[cfg(windows)]
mod imp {
    use windows::core::HSTRING;
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Media::Audio::{AudioPlaybackConnection, AudioPlaybackConnectionState};

    struct Conn {
        id: String,
        name: String,
        conn: AudioPlaybackConnection,
    }

    #[derive(Default)]
    pub struct Conns(Vec<Conn>);

    impl Conns {
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        pub fn clear(&mut self) {
            for c in self.0.drain(..) {
                let _ = c.conn.Close();
            }
        }

        /// Starts a connection for each paired phone that can stream to this PC.
        pub fn refresh(&mut self) -> Result<(), String> {
            let sel = AudioPlaybackConnection::GetDeviceSelector().map_err(|e| e.message().to_string())?;
            let found = DeviceInformation::FindAllAsyncAqsFilter(&sel)
                .and_then(|op| op.join())
                .map_err(|e| format!("找不到藍牙（這台電腦的藍牙關著，或 Windows 版本太舊）：{}", e.message()))?;
            let mut seen = Vec::new();
            for d in found {
                let (Ok(id), Ok(name)) = (d.Id(), d.Name()) else { continue };
                let id = id.to_string();
                seen.push(id.clone());
                if self.0.iter().any(|c| c.id == id) {
                    continue;
                }
                match start(&id) {
                    Ok(conn) => self.0.push(Conn { id, name: name.to_string(), conn }),
                    Err(e) => eprintln!("[kara] 藍牙 {name}: {e}"),
                }
            }
            // Unpaired phones go away.
            self.0.retain(|c| {
                let keep = seen.contains(&c.id);
                if !keep {
                    let _ = c.conn.Close();
                }
                keep
            });
            Ok(())
        }

        pub fn names(&self) -> Vec<String> {
            self.0.iter().map(|c| c.name.clone()).collect()
        }

        pub fn connected(&self) -> Option<String> {
            self.0
                .iter()
                .find(|c| c.conn.State().map(|s| s == AudioPlaybackConnectionState::Opened).unwrap_or(false))
                .map(|c| c.name.clone())
        }
    }

    fn start(id: &str) -> windows::core::Result<AudioPlaybackConnection> {
        let conn = AudioPlaybackConnection::TryCreateFromId(&HSTRING::from(id))?;
        // Started = the phone may connect whenever it picks this PC as its speaker.
        conn.StartAsync()?.join()?;
        Ok(conn)
    }

    impl Drop for Conns {
        fn drop(&mut self) {
            self.clear();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    #[derive(Default)]
    pub struct Conns;
    impl Conns {
        pub fn is_empty(&self) -> bool {
            true
        }
        pub fn clear(&mut self) {}
        pub fn refresh(&mut self) -> Result<(), String> {
            Ok(())
        }
        pub fn names(&self) -> Vec<String> {
            Vec::new()
        }
        pub fn connected(&self) -> Option<String> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_names() {
        assert!(is_cable_capture("CABLE Output (VB-Audio Virtual Cable)"));
        assert!(!is_cable_capture("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_cable_render("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(!is_cable_capture("Line (Yamaha Steinberg USB Audio)"));
    }
}
