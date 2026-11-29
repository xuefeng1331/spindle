//! What the pocket player's screen shows. Task 19 fills in the menu, browsing and settings.

/// The pocket screen's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PocketScreen {
    #[default]
    NowPlaying,
    Menu,
    Folders,
    Folder(usize),
    Playlists,
    Playlist(usize),
    Settings,
}
