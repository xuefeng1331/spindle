//! MPRIS: Spindle as a media player on the session bus, so YukiShell's bar and lock screen show the song and the
//! media keys (playerctl) control it.
use crossbeam_channel::Sender;
use iced::futures::channel::mpsc;
use iced::futures::executor::LocalPool;
use iced::futures::{StreamExt, future};
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time};
use crate::config::Repeat;
use std::path::PathBuf;

/// What the bar and lock screen show for the song.
#[derive(Debug, Clone, PartialEq)]
pub struct MprisMeta {
    pub title: String,
    pub artist: Option<String>,
    /// The cached cover picture.
    pub art: Option<PathBuf>,
    pub length_secs: f64,
    pub track_id: u64,
}

/// A control from the bar, the lock screen or a media key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MprisCmd {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// Seconds forward (negative: back).
    Seek(f64),
    SetPosition(f64),
    SetShuffle(bool),
    SetRepeat(Repeat),
    /// Bring the window forward.
    Raise,
}

enum Update {
    Meta(MprisMeta),
    Playing(bool),
    Position(f64),
    Seeked(f64),
    Order(bool, Repeat),
}

/// Spindle's side of the player, which runs on a thread of its own. Calls never block.
pub struct MprisHandle {
    tx: mpsc::UnboundedSender<Update>,
}

impl MprisHandle {
    pub fn set_meta(&self, m: MprisMeta) {
        let _ = self.tx.unbounded_send(Update::Meta(m));
    }

    pub fn set_playing(&self, playing: bool) {
        let _ = self.tx.unbounded_send(Update::Playing(playing));
    }

    /// Where playback is (read by the bar when it asks; no signal).
    pub fn set_position(&self, secs: f64) {
        let _ = self.tx.unbounded_send(Update::Position(secs));
    }

    /// Shuffle and repeat, as the shell's widget shows them.
    pub fn set_order(&self, shuffle: bool, repeat: Repeat) {
        let _ = self.tx.unbounded_send(Update::Order(shuffle, repeat));
    }

    /// Playback jumped (a seek): tells listeners at once.
    pub fn seeked(&self, secs: f64) {
        let _ = self.tx.unbounded_send(Update::Seeked(secs));
    }
}

/// What to tell listeners about the position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PositionReport {
    /// A change they can't predict (a seek, a scrub, a new song, a move while paused): the Seeked signal.
    Jump(f64),
    /// Playing on as expected: the property only, once a second.
    Steady(f64),
}

/// `last` is the position last told and how many seconds ago.
pub fn position_report(playing: bool, pos: f64, last: Option<(f64, f64)>) -> Option<PositionReport> {
    let Some((told, ago)) = last else { return Some(PositionReport::Jump(pos)) };
    // listeners carry the position on by themselves while playing; the record's spin-up and spin-down stay well
    // inside half a second of that
    let (expected, slack) = if playing { (told + ago, 0.5) } else { (told, 0.05) };
    if (pos - expected).abs() > slack {
        Some(PositionReport::Jump(pos))
    } else if playing && ago >= 1.0 {
        Some(PositionReport::Steady(pos))
    } else {
        None
    }
}

fn loop_status(r: Repeat) -> LoopStatus {
    match r {
        Repeat::Off => LoopStatus::None,
        Repeat::One => LoopStatus::Track,
        Repeat::All => LoopStatus::Playlist,
    }
}

fn time(secs: f64) -> Time {
    Time::from_micros((secs.max(0.0) * 1e6) as i64)
}

fn metadata(m: MprisMeta) -> Metadata {
    let mut b = Metadata::builder().title(m.title).length(time(m.length_secs));
    if let Ok(id) = mpris_server::TrackId::try_from(format!("/org/spindle/track/{}", m.track_id)) {
        b = b.trackid(id);
    }
    if let Some(a) = m.artist {
        b = b.artist([a]);
    }
    if let Some(art) = m.art {
        b = b.art_url(format!("file://{}", art.display()));
    }
    b.build()
}

/// Puts Spindle on the session bus as `org.mpris.MediaPlayer2.spindle`; controls arrive on `to_ui`. Without a bus
/// the thread logs why and ends, and the handle's calls go nowhere.
pub fn spawn(to_ui: Sender<MprisCmd>) -> MprisHandle {
    let (tx, mut rx) = mpsc::unbounded();
    let thread = std::thread::Builder::new().name("spindle-mpris".into()).spawn(move || {
        LocalPool::new().run_until(async move {
            let built = Player::builder("spindle")
                .identity("Spindle")
                .desktop_entry("spindle")
                .can_play(true)
                .can_pause(true)
                .can_go_next(true)
                .can_go_previous(true)
                .can_seek(true)
                .can_control(true)
                .can_raise(true)
                .build()
                .await;
            let player = match built {
                Ok(p) => p,
                Err(e) => return eprintln!("spindle: no media player on the session bus: {e}"),
            };
            let on = |cmd: MprisCmd| {
                let to_ui = to_ui.clone();
                move |_: &Player| {
                    let _ = to_ui.send(cmd);
                }
            };
            player.connect_play_pause(on(MprisCmd::PlayPause));
            player.connect_play(on(MprisCmd::Play));
            player.connect_pause(on(MprisCmd::Pause));
            player.connect_next(on(MprisCmd::Next));
            player.connect_previous(on(MprisCmd::Previous));
            player.connect_raise(on(MprisCmd::Raise));
            let ui = to_ui.clone();
            player.connect_set_shuffle(move |_, on| {
                let _ = ui.send(MprisCmd::SetShuffle(on));
            });
            let ui = to_ui.clone();
            player.connect_set_loop_status(move |_, l| {
                let _ = ui.send(MprisCmd::SetRepeat(match l {
                    LoopStatus::None => Repeat::Off,
                    LoopStatus::Track => Repeat::One,
                    LoopStatus::Playlist => Repeat::All,
                }));
            });
            let ui = to_ui.clone();
            player.connect_seek(move |_, by| {
                let _ = ui.send(MprisCmd::Seek(by.as_micros() as f64 / 1e6));
            });
            let ui = to_ui.clone();
            player.connect_set_position(move |_, _, at| {
                let _ = ui.send(MprisCmd::SetPosition(at.as_micros() as f64 / 1e6));
            });
            let updates = async {
                while let Some(u) = rx.next().await {
                    let sent = match u {
                        Update::Meta(m) => player.set_metadata(metadata(m)).await,
                        Update::Playing(p) => player.set_playback_status(if p { PlaybackStatus::Playing } else { PlaybackStatus::Paused }).await,
                        Update::Position(secs) => Ok(player.set_position(time(secs))),
                        Update::Seeked(secs) => {
                            player.set_position(time(secs));
                            player.seeked(time(secs)).await
                        }
                        Update::Order(shuffle, repeat) => match player.set_shuffle(shuffle).await {
                            Ok(()) => player.set_loop_status(loop_status(repeat)).await,
                            e => e,
                        },
                    };
                    if let Err(e) = sent {
                        eprintln!("spindle: media player update failed: {e}");
                    }
                }
            };
            future::join(player.run(), updates).await;
        });
    });
    if let Err(e) = thread {
        eprintln!("spindle: no media player thread: {e}");
    }
    MprisHandle { tx }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::Duration;

    #[test]
    fn position_reports_jumps_and_a_steady_beat() {
        use PositionReport::*;
        assert_eq!(position_report(false, 0.0, None), Some(Jump(0.0)), "first time: tell it");
        assert_eq!(position_report(false, 0.0, Some((85.0, 3.0))), Some(Jump(0.0)), "paused, new song or ⏮: a jump");
        assert_eq!(position_report(false, 86.2, Some((85.0, 3.0))), Some(Jump(86.2)), "paused, the record turned by hand");
        assert_eq!(position_report(false, 85.0, Some((85.0, 30.0))), None, "paused and still: nothing");
        assert_eq!(position_report(true, 10.3, Some((10.0, 0.3))), None, "playing on: wait for the beat");
        assert_eq!(position_report(true, 11.0, Some((10.0, 1.0))), Some(Steady(11.0)), "once a second");
        assert_eq!(position_report(true, 40.0, Some((10.0, 0.3))), Some(Jump(40.0)), "a scrub or seek while playing");
        assert_eq!(position_report(true, 0.1, Some((233.0, 0.2))), Some(Jump(0.1)), "the next song started");
    }

    /// The tests share one bus name, so they take turns.
    static BUS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    #[ignore = "needs its own session bus: dbus-run-session -- cargo test --lib mpris -- --ignored"]
    fn playerctl_sees_spindle() {
        let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = crossbeam_channel::unbounded();
        let h = spawn(tx);
        h.set_meta(MprisMeta { title: "Sine A".into(), artist: Some("Spindle tests".into()), art: None, length_secs: 2.0, track_id: 1 });
        h.set_playing(true);
        std::thread::sleep(Duration::from_millis(300));
        let out = Command::new("playerctl").args(["-p", "spindle", "metadata", "title"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Sine A");
        let status = Command::new("playerctl").args(["-p", "spindle", "status"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&status.stdout).trim(), "Playing");
        Command::new("playerctl").args(["-p", "spindle", "pause"]).status().unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(MprisCmd::Pause));
        Command::new("playerctl").args(["-p", "spindle", "position", "30"]).status().unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(MprisCmd::SetPosition(30.0)));
    }

    fn playerctl(args: &[&str]) -> String {
        let out = Command::new("playerctl").args(["-p", "spindle"]).args(args).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    #[ignore = "needs its own session bus: dbus-run-session -- cargo test --lib mpris -- --ignored"]
    fn shell_widget_controls_shuffle_loop_and_raise() {
        let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = crossbeam_channel::unbounded();
        let h = spawn(tx);
        h.set_order(true, Repeat::All);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((playerctl(&["shuffle"]).as_str(), playerctl(&["loop"]).as_str()), ("On", "Playlist"), "Spindle's order shows");
        playerctl(&["shuffle", "Off"]);
        assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(MprisCmd::SetShuffle(false)));
        playerctl(&["loop", "Track"]);
        assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(MprisCmd::SetRepeat(Repeat::One)));
        let busctl = |args: &[&str]| {
            let out = Command::new("busctl").args(["--user"]).args(args).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(busctl(&["get-property", "org.mpris.MediaPlayer2.spindle", "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2", "CanRaise"]), "b true");
        busctl(&["call", "org.mpris.MediaPlayer2.spindle", "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2", "Raise"]);
        assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(MprisCmd::Raise));
    }
}
