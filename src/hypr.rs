//! Hyprland IPC over its Unix socket: find our own window, then move and resize it exactly.
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// On Hyprland (its instance is in the environment).
pub fn available() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn socket() -> Option<PathBuf> {
    let run = std::env::var_os("XDG_RUNTIME_DIR")?;
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(PathBuf::from(run).join("hypr").join(sig).join(".socket.sock"))
}

/// Sends one request (`j/clients`, `dispatch …`, `[[BATCH]]…`) and reads the reply to the end.
pub fn request(cmd: &str) -> io::Result<String> {
    let path = socket().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not on Hyprland"))?;
    let mut s = UnixStream::connect(path)?;
    s.set_read_timeout(Some(Duration::from_millis(500)))?;
    s.write_all(cmd.as_bytes())?;
    let mut reply = String::new();
    s.read_to_string(&mut reply)?;
    Ok(reply)
}

/// Our window as Hyprland sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub address: String,
    pub at: (i32, i32),
    pub size: (u32, u32),
}

/// The window in a `j/clients` reply that belongs to process `pid`.
pub fn pick_own(json: &str, pid: u32) -> Option<Client> {
    let clients: serde_json::Value = serde_json::from_str(json).ok()?;
    let c = clients.as_array()?.iter().find(|c| c["pid"].as_u64() == Some(pid as u64))?;
    let pair = |v: &serde_json::Value| Some((v[0].as_i64()?, v[1].as_i64()?));
    let (x, y) = pair(&c["at"])?;
    let (w, h) = pair(&c["size"])?;
    Some(Client { address: c["address"].as_str()?.to_string(), at: (x as i32, y as i32), size: (w as u32, h as u32) })
}

pub fn own() -> Option<Client> {
    pick_own(&request("j/clients").ok()?, std::process::id())
}

pub fn own_address() -> Option<String> {
    own().map(|c| c.address)
}

/// Moves the window to (x, y). Hyprland reads a move without "exact" as absolute anyway (Task 1 spike).
pub fn move_cmd(addr: &str, x: i32, y: i32) -> String {
    format!(r#"dispatch hl.dsp.window.move({{ x = {x}, y = {y}, "exact", window = "address:{addr}" }})"#)
}

pub fn resize_cmd(addr: &str, w: u32, h: u32) -> String {
    format!(r#"dispatch hl.dsp.window.resize({{ x = {w}, y = {h}, "exact", window = "address:{addr}" }})"#)
}

/// Resizes to w×h keeping the top-left corner (Hyprland's resize keeps the centre), in one batch so both land in
/// the same frame: an old picture Hyprland shows until the new one comes is then still in the right place.
pub fn regrow_cmd(c: &Client, w: u32, h: u32) -> String {
    format!("[[BATCH]]{};{}", resize_cmd(&c.address, w, h), move_cmd(&c.address, c.at.0, c.at.1))
}

/// Brings the window forward, switching to its workspace (the shell's player widget asks this through MPRIS).
pub fn focus_cmd(addr: &str) -> String {
    format!(r#"dispatch hl.dsp.focus({{ window = "address:{addr}" }})"#)
}

pub fn set_prop_cmd(addr: &str, prop: &str, value: &str) -> String {
    format!(r#"dispatch hl.dsp.window.set_prop({{ prop = "{prop}", value = "{value}", window = "address:{addr}" }})"#)
}

/// The player draws its own body, rounded corners and shadow on a transparent window, so the compositor's
/// decorations would frame it in a rectangle: no border, shadow, blur behind the clear margin, dimming or
/// inactive fade. No move/resize animation either, so growing for the library doesn't slide or stretch it.
/// Hyprland has no per-window rounding toggle; with no border, shadow or blur there is nothing for it to round.
pub fn plain_look_cmd(addr: &str) -> String {
    const PROPS: [(&str, &str); 9] = [
        ("no_anim", "true"), // "1" is accepted but does nothing; "true" works
        ("border_size", "0"),
        ("no_shadow", "true"),
        ("no_blur", "true"),
        ("no_dim", "true"),
        ("opacity", "1.0"),
        ("opacity_override", "true"),
        ("opacity_inactive", "1.0"),
        ("opacity_inactive_override", "true"),
    ];
    let cmds: Vec<String> = PROPS.iter().map(|(p, v)| set_prop_cmd(addr, p, v)).collect();
    format!("[[BATCH]]{}", cmds.join(";"))
}

/// Resizes to w×h around the window's centre, where a window rule placed it.
pub fn fit_cmd(c: &Client, w: u32, h: u32) -> String {
    let x = c.at.0 + (c.size.0 as i32 - w as i32) / 2;
    let y = c.at.1 + (c.size.1 as i32 - h as i32) / 2;
    format!("[[BATCH]]{};{}", resize_cmd(&c.address, w, h), move_cmd(&c.address, x, y))
}

fn send(cmd: &str) -> io::Result<()> {
    let reply = request(cmd)?;
    if reply.lines().all(|l| l.trim().is_empty() || l.trim() == "ok") {
        Ok(())
    } else {
        Err(io::Error::other(format!("hyprland: {}", reply.trim())))
    }
}

/// Moves our window by (dx, dy). Does nothing off Hyprland.
pub fn move_by(dx: i32, dy: i32) -> io::Result<()> {
    match own() {
        Some(c) => send(&move_cmd(&c.address, c.at.0 + dx, c.at.1 + dy)),
        None => Ok(()),
    }
}

/// Sets our window's size exactly (window rules may have picked another). Does nothing off Hyprland.
pub fn resize_exact(w: u32, h: u32) -> io::Result<()> {
    match own() {
        Some(c) => send(&resize_cmd(&c.address, w, h)),
        None => Ok(()),
    }
}

/// Once our window is mapped (waiting up to 10 s: a cold start alone took 1.9 s in the Task 1 spike): drops the compositor's decorations
/// (its opening animation has played by then) and gives it w×h around the centre a window rule placed it at.
/// Blocks: run it on a thread of its own.
pub fn fit_when_mapped(w: u32, h: u32) -> io::Result<()> {
    if !available() {
        return Ok(());
    }
    for _ in 0..200 {
        if let Some(c) = own() {
            send(&plain_look_cmd(&c.address))?;
            return if c.size == (w, h) { Ok(()) } else { send(&fit_cmd(&c, w, h)) };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "our window never showed up in hyprland's clients"))
}

/// Grows or shrinks our window to w×h keeping its right edge in place. Does nothing off Hyprland.
pub fn regrow(w: u32, h: u32) -> io::Result<()> {
    match own() {
        Some(c) => send(&regrow_cmd(&c, w, h)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"[
        {"address": "0x55aa", "at": [10, 20], "size": [900, 560], "pid": 111, "class": "kitty"},
        {"address": "0xabc", "at": [1274, 313], "size": [272, 454], "pid": 4242, "class": "spindle"}
    ]"#;

    #[test]
    fn move_cmd_exact() {
        assert_eq!(move_cmd("0xabc", 818, 313), r#"dispatch hl.dsp.window.move({ x = 818, y = 313, "exact", window = "address:0xabc" })"#);
    }

    #[test]
    fn resize_cmd_exact() {
        assert_eq!(resize_cmd("0xabc", 272, 454), r#"dispatch hl.dsp.window.resize({ x = 272, y = 454, "exact", window = "address:0xabc" })"#);
    }

    #[test]
    fn own_address_parses_clients_json() {
        assert_eq!(pick_own(CLIENTS, 4242), Some(Client { address: "0xabc".into(), at: (1274, 313), size: (272, 454) }));
        assert_eq!(pick_own(CLIENTS, 7), None);
        assert_eq!(pick_own("not json", 4242), None);
    }

    #[test]
    fn focus_cmd_exact() {
        assert_eq!(focus_cmd("0x5f2a"), r#"dispatch hl.dsp.focus({ window = "address:0x5f2a" })"#);
    }

    #[test]
    fn set_prop_cmd_exact() {
        assert_eq!(set_prop_cmd("0xabc", "no_anim", "true"), r#"dispatch hl.dsp.window.set_prop({ prop = "no_anim", value = "true", window = "address:0xabc" })"#);
    }

    #[test]
    fn plain_look_drops_every_decoration() {
        let cmd = plain_look_cmd("0xabc");
        assert!(cmd.starts_with("[[BATCH]]"));
        let sent: Vec<&str> = cmd.trim_start_matches("[[BATCH]]").split(';').collect();
        let want = [
            ("no_anim", "true"),
            ("border_size", "0"),
            ("no_shadow", "true"),
            ("no_blur", "true"),
            ("no_dim", "true"),
            ("opacity", "1.0"),
            ("opacity_override", "true"),
            ("opacity_inactive", "1.0"),
            ("opacity_inactive_override", "true"),
        ];
        assert_eq!(sent, want.iter().map(|(p, v)| set_prop_cmd("0xabc", p, v)).collect::<Vec<_>>());
    }

    #[test]
    fn first_fit_keeps_the_centre() {
        // the float-new-windows rule centres a 900×560 window at (510, 274)
        let c = Client { address: "0xabc".into(), at: (510, 274), size: (900, 560) };
        assert_eq!(
            fit_cmd(&c, 272, 454),
            "[[BATCH]]".to_string() + &resize_cmd("0xabc", 272, 454) + ";" + &move_cmd("0xabc", 824, 327)
        );
    }

    #[test]
    fn regrow_keeps_the_top_left_corner() {
        // Hyprland's resize keeps the centre; the move in the same batch puts the corner back before it draws
        let c = Client { address: "0xabc".into(), at: (1274, 313), size: (272, 454) };
        assert_eq!(
            regrow_cmd(&c, 728, 454),
            "[[BATCH]]".to_string() + &resize_cmd("0xabc", 728, 454) + ";" + &move_cmd("0xabc", 1274, 313)
        );
    }
}
