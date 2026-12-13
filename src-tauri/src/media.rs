//! Windows media keys and the system "now playing" overlay (SMTC), through souvlaki.
//! The controls live on the window thread (WinRT objects there are not shared across threads);
//! every update hops onto that thread. Anywhere else, or when Windows refuses, TekMusic carries on
//! without them and says why in the log.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub playing: bool,
    pub stopped: bool,
}

#[cfg(windows)]
mod imp {
    use super::MediaInfo;
    use crate::Action;
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use std::cell::RefCell;
    use std::time::Duration;
    use tauri::{AppHandle, Manager};

    thread_local! {
        static CONTROLS: RefCell<Option<MediaControls>> = const { RefCell::new(None) };
    }

    /// Call on the window thread (Tauri's setup hook).
    pub fn init(app: &AppHandle) -> Result<String, String> {
        let w = app.get_webview_window("main").ok_or("no main window")?;
        let hwnd = w.hwnd().map_err(|e| e.to_string())?;
        let config = PlatformConfig { display_name: "TekMusic", dbus_name: "ae.overseer.tekmusic", hwnd: Some(hwnd.0 as *mut std::ffi::c_void) };
        let mut c = MediaControls::new(config).map_err(|e| format!("{e:?}"))?;
        let handle = app.clone();
        c.attach(move |ev: MediaControlEvent| {
            let a = match ev {
                MediaControlEvent::Play | MediaControlEvent::Pause | MediaControlEvent::Toggle => Some(Action::PlayPause),
                MediaControlEvent::Next => Some(Action::Next),
                MediaControlEvent::Previous => Some(Action::Previous),
                MediaControlEvent::Stop => Some(Action::Stop),
                _ => None,
            };
            if let Some(a) = a {
                crate::perform(&handle, a);
            }
        })
        .map_err(|e| format!("{e:?}"))?;
        CONTROLS.with(|cell| *cell.borrow_mut() = Some(c));
        Ok("Windows media keys and overlay on".into())
    }

    pub fn update(app: &AppHandle, info: MediaInfo) {
        let _ = app.run_on_main_thread(move || {
            CONTROLS.with(|cell| {
                if let Some(c) = cell.borrow_mut().as_mut() {
                    let _ = c.set_metadata(MediaMetadata {
                        title: Some(&info.title),
                        artist: Some(&info.artist),
                        album: Some(&info.album),
                        cover_url: None,
                        duration: Some(Duration::from_millis(info.duration_ms)),
                    });
                    let progress = Some(MediaPosition(Duration::from_millis(info.position_ms)));
                    let _ = c.set_playback(if info.stopped {
                        MediaPlayback::Stopped
                    } else if info.playing {
                        MediaPlayback::Playing { progress }
                    } else {
                        MediaPlayback::Paused { progress }
                    });
                }
            });
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::MediaInfo;
    use tauri::AppHandle;
    pub fn init(_app: &AppHandle) -> Result<String, String> {
        Err("system media keys are a Windows feature in TekMusic 0.1; skipped on this system".into())
    }
    pub fn update(_app: &AppHandle, _info: MediaInfo) {}
}

pub use imp::{init, update};
