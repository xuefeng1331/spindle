//! Hyprland IPC over its Unix socket: find our own window, then move and resize it exactly.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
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
    pub monitor: i64,
}

/// The window in a `j/clients` reply that belongs to process `pid`.
pub fn pick_own(json: &str, pid: u32) -> Option<Client> {
    let clients: serde_json::Value = serde_json::from_str(json).ok()?;
    let c = clients.as_array()?.iter().find(|c| c["pid"].as_u64() == Some(pid as u64))?;
    let pair = |v: &serde_json::Value| Some((v[0].as_i64()?, v[1].as_i64()?));
    let (x, y) = pair(&c["at"])?;
    let (w, h) = pair(&c["size"])?;
    let monitor = c["monitor"].as_i64().unwrap_or(0);
    Some(Client { address: c["address"].as_str()?.to_string(), at: (x as i32, y as i32), size: (w as u32, h as u32), monitor })
}

/// The left and right edges of monitor `id`'s area that windows may use (bars reserve the rest), from `j/monitors`.
pub fn usable_x(json: &str, id: i64) -> Option<(i32, i32)> {
    let monitors: serde_json::Value = serde_json::from_str(json).ok()?;
    let m = monitors.as_array()?.iter().find(|m| m["id"].as_i64() == Some(id))?;
    let turned = m["transform"].as_i64().unwrap_or(0) % 2 == 1;
    let px = m[if turned { "height" } else { "width" }].as_f64()?;
    let width = (px / m["scale"].as_f64().unwrap_or(1.0)).round() as i32;
    let x = m["x"].as_i64()? as i32;
    let reserved = |i: usize| m["reserved"][i].as_i64().unwrap_or(0) as i32;
    Some((x + reserved(0), x + width - reserved(2)))
}

/// Where the left edge goes as the window becomes `w` wide. Growing: where it is, or as far left as it takes to stay
/// inside `area`. Shrinking: back right by `shifted` (how far growing moved it), staying inside `area`.
pub fn regrow_x(c: &Client, w: u32, area: (i32, i32), shifted: i32) -> i32 {
    let room = area.1 - w as i32;
    if w > c.size.0 { c.at.0.min(room.max(area.0)) } else { (c.at.0 + shifted).min(room).max(c.at.0) }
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

/// Pins the window's smallest and largest size to w×h, so a drag on its border or the resize mouse bind can't
/// change it. Our own "exact" resizes still go through (checked in a nested Hyprland 0.57).
pub fn lock_cmds(addr: &str, w: u32, h: u32) -> [String; 2] {
    let size = format!("{w} {h}");
    [set_prop_cmd(addr, "min_size", &size), set_prop_cmd(addr, "max_size", &size)]
}

/// Floats the window; a window floated again goes back to where and how big it last floated.
pub fn float_cmd(addr: &str) -> String {
    format!(r#"dispatch hl.dsp.window.float({{ action = "enable", window = "address:{addr}" }})"#)
}

/// Resizes to w×h with the left edge at `x` (Hyprland's resize keeps the centre), in one batch so both land in
/// the same frame: an old picture Hyprland shows until the new one comes is then still in the right place.
pub fn regrow_cmd(c: &Client, w: u32, h: u32, x: i32) -> String {
    let [min, max] = lock_cmds(&c.address, w, h);
    format!("[[BATCH]]{min};{max};{};{}", resize_cmd(&c.address, w, h), move_cmd(&c.address, x, c.at.1))
}

/// Brings the window forward, switching to its workspace (the shell's player widget asks this through MPRIS).
pub fn focus_cmd(addr: &str) -> String {
    format!(r#"dispatch hl.dsp.focus({{ window = "address:{addr}" }})"#)
}

pub fn set_prop_cmd(addr: &str, prop: &str, value: &str) -> String {
    format!(r#"dispatch hl.dsp.window.set_prop({{ prop = "{prop}", value = "{value}", window = "address:{addr}" }})"#)
}

/// The window is the player's body: the compositor rounds it like the body (`radius` px, circular corners) and
/// gives it the desktop's shadow, but no border, blur, dimming or inactive fade. No move/resize animation either,
/// so growing for the library doesn't slide or stretch it.
pub fn look_cmd(addr: &str, radius: u32) -> String {
    let radius = radius.to_string();
    let props = [
        ("no_anim", "true"), // "1" is accepted but does nothing; "true" works
        ("border_size", "0"),
        ("no_shadow", "false"),
        ("rounding", radius.as_str()),
        ("rounding_power", "2"),
        ("no_blur", "true"),
        ("no_dim", "true"),
        ("opacity", "1.0"),
        ("opacity_override", "true"),
        ("opacity_inactive", "1.0"),
        ("opacity_inactive_override", "true"),
    ];
    let cmds: Vec<String> = props.iter().map(|(p, v)| set_prop_cmd(addr, p, v)).collect();
    format!("[[BATCH]]{}", cmds.join(";"))
}

/// Floats the window (without a window rule it may have opened as a tile) and gives it w×h, locked, around the
/// centre where a window rule or the layout placed it.
pub fn fit_cmd(c: &Client, w: u32, h: u32) -> String {
    let x = c.at.0 + (c.size.0 as i32 - w as i32) / 2;
    let y = c.at.1 + (c.size.1 as i32 - h as i32) / 2;
    let [min, max] = lock_cmds(&c.address, w, h);
    format!("[[BATCH]]{};{min};{max};{};{}", float_cmd(&c.address), resize_cmd(&c.address, w, h), move_cmd(&c.address, x, y))
}

/// Whether a line from Hyprland's event socket says window `addr` was floated (true) or tiled (false).
pub fn floating_change(line: &str, addr: &str) -> Option<bool> {
    let (window, floating) = line.strip_prefix("changefloatingmode>>")?.split_once(',')?;
    (window == addr.trim_start_matches("0x")).then_some(floating == "1")
}

static TILED: AtomicBool = AtomicBool::new(false);

/// Whether something has just tiled our window and `keep_floating` is floating it again.
pub fn tiled() -> bool {
    TILED.load(Ordering::Relaxed)
}

/// Takes the window out of fullscreen and out of maximized; a window that is neither stays as it is.
pub fn windowed_cmd(addr: &str) -> String {
    format!(
        r#"[[BATCH]]dispatch hl.dsp.window.fullscreen({{ action = "unset", window = "address:{addr}" }});dispatch hl.dsp.window.fullscreen({{ mode = "maximized", action = "unset", window = "address:{addr}" }})"#
    )
}

/// Floats window `addr` again whenever something tiles it (a toggle-floating bind, say), and takes it out of
/// fullscreen or maximized: it is the player's body and can't be laid out any other way. Hyprland then puts it
/// back where and how big it was. Blocks for as long as Hyprland runs: run it on a thread of its own.
pub fn keep_floating(addr: &str) -> io::Result<()> {
    let path = socket().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not on Hyprland"))?.with_file_name(".socket2.sock");
    for line in BufReader::new(UnixStream::connect(path)?).lines() {
        let line = line?;
        // the event doesn't say whose window it is: undoing it on ours does nothing when it was another's
        if line == "fullscreen>>1" {
            send(&windowed_cmd(addr))?;
        }
        match floating_change(&line, addr) {
            Some(false) => {
                TILED.store(true, Ordering::Relaxed);
                send(&float_cmd(addr))?;
            }
            Some(true) => TILED.store(false, Ordering::Relaxed),
            None => {}
        }
    }
    Ok(())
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

/// Gives our window w×h back, floating and locked, after something else resized it. Around its centre, since
/// Hyprland's resize keeps the centre: it ends up where it was. Does nothing off Hyprland.
pub fn refit(w: u32, h: u32) -> io::Result<()> {
    match own() {
        Some(c) => send(&fit_cmd(&c, w, h)),
        None => Ok(()),
    }
}

/// Once our window is mapped (waiting up to 10 s: a cold start alone took 1.9 s in the Task 1 spike): drops the compositor's decorations
/// (its opening animation has played by then) and gives it w×h, floating and locked, around the centre a window rule placed it at.
/// Blocks: run it on a thread of its own.
pub fn fit_when_mapped(w: u32, h: u32, radius: u32) -> io::Result<()> {
    let done = fit(w, h, radius);
    FITTED.store(true, Ordering::Relaxed);
    done
}

static FITTED: AtomicBool = AtomicBool::new(false);

/// Whether the first fit is over: until then the window's size is the window rules' and `fit_when_mapped`'s.
pub fn fitted() -> bool {
    FITTED.load(Ordering::Relaxed)
}

fn fit(w: u32, h: u32, radius: u32) -> io::Result<()> {
    if !available() {
        return Ok(());
    }
    for _ in 0..200 {
        if let Some(c) = own() {
            send(&look_cmd(&c.address, radius))?;
            return send(&fit_cmd(&c, w, h));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "our window never showed up in hyprland's clients"))
}

/// Grows or shrinks our window to w×h keeping its top-left corner, except that growing moves it left as far as it
/// must to stay on its monitor, and shrinking moves it back by `shifted`. Returns how far it moved left (negative:
/// right; 0 off Hyprland, where it does nothing).
pub fn regrow(w: u32, h: u32, shifted: i32) -> io::Result<i32> {
    let Some(c) = own() else { return Ok(0) };
    let area = request("j/monitors").ok().and_then(|j| usable_x(&j, c.monitor)).unwrap_or((i32::MIN / 2, i32::MAX / 2));
    let x = regrow_x(&c, w, area, shifted);
    send(&regrow_cmd(&c, w, h, x))?;
    Ok(c.at.0 - x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"[
        {"address": "0x55aa", "at": [10, 20], "size": [900, 560], "pid": 111, "class": "kitty"},
        {"address": "0xabc", "at": [1274, 313], "size": [272, 454], "pid": 4242, "class": "spindle", "monitor": 1}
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
        assert_eq!(pick_own(CLIENTS, 4242), Some(Client { address: "0xabc".into(), at: (1274, 313), size: (272, 454), monitor: 1 }));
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
    fn the_look_keeps_the_shadow_and_rounds_like_the_body() {
        let cmd = look_cmd("0xabc", 45);
        assert!(cmd.starts_with("[[BATCH]]"));
        let sent: Vec<&str> = cmd.trim_start_matches("[[BATCH]]").split(';').collect();
        let want = [
            ("no_anim", "true"),
            ("border_size", "0"),
            ("no_shadow", "false"),
            ("rounding", "45"),
            ("rounding_power", "2"),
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
    fn first_fit_floats_locks_and_keeps_the_centre() {
        // the float-new-windows rule centres a 900×560 window at (510, 274)
        let c = Client { address: "0xabc".into(), at: (510, 274), size: (900, 560), monitor: 0 };
        let [min, max] = lock_cmds("0xabc", 272, 454);
        assert_eq!(
            fit_cmd(&c, 272, 454),
            format!("[[BATCH]]{};{min};{max};{};{}", float_cmd("0xabc"), resize_cmd("0xabc", 272, 454), move_cmd("0xabc", 824, 327))
        );
    }

    #[test]
    fn regrow_keeps_the_top_left_corner_and_the_lock() {
        // Hyprland's resize keeps the centre; the move in the same batch puts the corner back before it draws
        let c = Client { address: "0xabc".into(), at: (1274, 313), size: (272, 454), monitor: 0 };
        let [min, max] = lock_cmds("0xabc", 728, 454);
        assert_eq!(
            regrow_cmd(&c, 728, 454, 1274),
            format!("[[BATCH]]{min};{max};{};{}", resize_cmd("0xabc", 728, 454), move_cmd("0xabc", 1274, 313)),
            "the shadow is left alone: the window is the body all the way"
        );
    }

    #[test]
    fn the_lock_pins_the_smallest_and_largest_size() {
        assert_eq!(
            lock_cmds("0xabc", 336, 609),
            [set_prop_cmd("0xabc", "min_size", "336 609"), set_prop_cmd("0xabc", "max_size", "336 609")]
        );
    }

    #[test]
    fn float_cmd_exact() {
        assert_eq!(float_cmd("0xabc"), r#"dispatch hl.dsp.window.float({ action = "enable", window = "address:0xabc" })"#);
    }

    #[test]
    fn windowed_undoes_fullscreen_and_maximized() {
        assert_eq!(
            windowed_cmd("0xabc"),
            r#"[[BATCH]]dispatch hl.dsp.window.fullscreen({ action = "unset", window = "address:0xabc" });dispatch hl.dsp.window.fullscreen({ mode = "maximized", action = "unset", window = "address:0xabc" })"#
        );
    }

    #[test]
    fn only_our_window_s_floating_changes_count() {
        // Hyprland's event socket names windows without the 0x
        assert_eq!(floating_change("changefloatingmode>>560351ec76d0,0", "0x560351ec76d0"), Some(false));
        assert_eq!(floating_change("changefloatingmode>>560351ec76d0,1", "0x560351ec76d0"), Some(true));
        assert_eq!(floating_change("changefloatingmode>>55aa,0", "0x560351ec76d0"), None, "another window");
        assert_eq!(floating_change("activewindow>>kitty,~", "0x560351ec76d0"), None);
        assert_eq!(floating_change("changefloatingmode>>560351ec76d0", "0x560351ec76d0"), None, "cut short");
    }

    #[test]
    fn a_monitor_s_usable_width_leaves_out_bars_and_follows_scale_and_rotation() {
        let monitors = r#"[
            {"id": 0, "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 0, "reserved": [0, 0, 0, 0]},
            {"id": 1, "x": 1920, "y": 0, "width": 2560, "height": 1440, "scale": 1.25, "transform": 0, "reserved": [40, 0, 60, 0]},
            {"id": 2, "x": 3968, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1, "reserved": [0, 0, 0, 0]}
        ]"#;
        assert_eq!(usable_x(monitors, 0), Some((0, 1920)));
        assert_eq!(usable_x(monitors, 1), Some((1960, 1920 + 2048 - 60)));
        assert_eq!(usable_x(monitors, 2), Some((3968, 3968 + 1080)), "turned on its side");
        assert_eq!(usable_x(monitors, 9), None);
    }

    #[test]
    fn growing_moves_left_only_as_far_as_it_must_and_shrinking_moves_back() {
        let pocket = |x| Client { address: "0xabc".into(), at: (x, 300), size: (408, 681), monitor: 0 };
        let wide = |x| Client { size: (1092, 681), ..pocket(x) };
        let area = (0, 1920);
        assert_eq!(regrow_x(&pocket(500), 1092, area, 0), 500, "room to the right: stays");
        assert_eq!(regrow_x(&pocket(1480), 1092, area, 0), 1920 - 1092, "near the edge: just fits");
        assert_eq!(regrow_x(&pocket(1480), 2400, area, 0), 0, "wider than the monitor: its left edge");
        assert_eq!(regrow_x(&pocket(-100), 1092, area, 0), -100, "never pulled right");
        assert_eq!(regrow_x(&wide(828), 408, area, 652), 1480, "back where it was");
        assert_eq!(regrow_x(&wide(1200), 408, area, 652), 1920 - 408, "dragged meanwhile: back, but not off the monitor");
        assert_eq!(regrow_x(&wide(1600), 408, area, 652), 1600, "never pulled left");
        assert_eq!(regrow_x(&wide(828), 408, area, 0), 828, "never moved: stays");
    }
}
