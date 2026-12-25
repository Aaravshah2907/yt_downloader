use std::collections::HashSet;

use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::backend::{
    BackupEntry, DeletedItem, DoctorInfo, DownloadRequest, HistoryItem, TaskStatus, TaskSummary,
};
use crate::theme::{Theme, ThemeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Download,
    Library,
    Maintenance,
    Doctor,
    About,
}

impl Tab {
    pub const ALL: &'static [Tab] = &[
        Tab::Download,
        Tab::Library,
        Tab::Maintenance,
        Tab::Doctor,
        Tab::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Download => "1 Download",
            Self::Library => "2 Library",
            Self::Maintenance => "3 Maintenance",
            Self::Doctor => "4 Doctor & Backups",
            Self::About => "5 About",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Download => Self::Library,
            Self::Library => Self::Maintenance,
            Self::Maintenance => Self::Doctor,
            Self::Doctor => Self::About,
            Self::About => Self::Download,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Download => Self::About,
            Self::Library => Self::Download,
            Self::Maintenance => Self::Library,
            Self::Doctor => Self::Maintenance,
            Self::About => Self::Doctor,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadField {
    Url,
    MediaType,
    Mode,
    Codec,
    Quality,
    Compact,
    OutputDir,
    AutoPoToken,
    NoMusicBrainz,
    SponsorBlock,
    DryRun,
}

impl DownloadField {
    pub const ALL: &'static [DownloadField] = &[
        DownloadField::Url,
        DownloadField::MediaType,
        DownloadField::Mode,
        DownloadField::Codec,
        DownloadField::Quality,
        DownloadField::Compact,
        DownloadField::OutputDir,
        DownloadField::AutoPoToken,
        DownloadField::NoMusicBrainz,
        DownloadField::SponsorBlock,
        DownloadField::DryRun,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilter {
    All,
    Audio,
    Video,
    Missing,
}

impl LibraryFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Audio,
            Self::Audio => Self::Video,
            Self::Video => Self::Missing,
            Self::Missing => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Missing => "missing",
        }
    }

    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "audio" => Self::Audio,
            "video" => Self::Video,
            "missing" => Self::Missing,
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MaintenanceOp {
    pub id: &'static str,
    pub label: &'static str,
    pub cli_flag: &'static str,
    pub description: &'static str,
}

pub const MAINTENANCE_OPS: &[MaintenanceOp] = &[
    MaintenanceOp {
        id: "prune",
        label: "Prune History",
        cli_flag: "--prune-history",
        description: "Remove missing or tiny invalid files from history (retains backups).",
    },
    MaintenanceOp {
        id: "repair",
        label: "Repair History",
        cli_flag: "--repair-history",
        description: "Reconcile stale MP3/M4A history paths when matching Opus files exist.",
    },
    MaintenanceOp {
        id: "optimize",
        label: "Optimize Library",
        cli_flag: "--optimize-library",
        description: "Convert MP3/M4A library files to 128k Opus + 600x600 art (with full backup).",
    },
    MaintenanceOp {
        id: "lyrics",
        label: "Sync Lyrics",
        cli_flag: "--sync-lyrics",
        description: "Backfill missing .lrc lyrics for Yt-Music tracks.",
    },
    MaintenanceOp {
        id: "playlists",
        label: "Gen Playlists",
        cli_flag: "--generate-playlists",
        description: "Generate Recent.m3u and genre .m3u playlists in MPD_PLAYLIST_DIR.",
    },
    MaintenanceOp {
        id: "backfill",
        label: "Backfill Tags",
        cli_flag: "--backfill-tags",
        description: "Backfill missing genre and comment tags (retains backups).",
    },
    MaintenanceOp {
        id: "review",
        label: "Review Metadata",
        cli_flag: "--review-metadata",
        description: "Retry MusicBrainz lookups on unresolved tracks.",
    },
    MaintenanceOp {
        id: "backfill-covers",
        label: "Backfill Covers",
        cli_flag: "--backfill-covers",
        description: "Fetch & embed YouTube cover art for all tracked audio files missing artwork.",
    },
    MaintenanceOp {
        id: "track-untracked",
        label: "Track Untracked",
        cli_flag: "--track-untracked",
        description: "Add untracked audio/video files on disk into download_history.json.",
    },
    MaintenanceOp {
        id: "redownload-all",
        label: "Redownload Library",
        cli_flag: "--redownload-all",
        description: "Rebuild every tracked entry from download_history.json (backups retained).",
    },
    MaintenanceOp {
        id: "batch",
        label: "Batch Download",
        cli_flag: "--batch-file",
        description: "Download multiple URLs sequentially (enter URLs via modal).",
    },
    MaintenanceOp {
        id: "refresh-cookies",
        label: "Refresh Cookies",
        cli_flag: "YT_COOKIES_FILE",
        description: "Pull fresh YouTube cookies from browser into YT_COOKIES_FILE (auto-refreshes every 15d).",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    ThemePicker { selected: usize },
    Help,
    Prompt { question: String, input: String },
    ConfirmDelete { video_ids: Vec<String>, title: String, delete_files: bool },
    ConfirmRestore { backup_path: String, backup_name: String, target_path: String },
    ConfirmDeleteBackup { path: String, name: String },
    ConfirmMaintenance { op_id: String, label: String, preview: String },
    DuplicateWarning { url: String, title: String, path: String },
    PlaylistChoice { url: String, start_immediately: bool },
    EditTags { video_id: String, fields: Vec<(String, String)>, focused: usize },
    TextInput { title: String, action: TextInputAction, input: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputAction {
    Subtitles {},
    ArtworkTimestamp,
    BatchUrls,
    MoveEntry { video_ids: Vec<String> },
}

pub struct DownloadForm {
    pub url: String,
    pub media_type: &'static str,
    pub playlist: bool,
    pub channel: bool,
    pub codec: &'static str,
    pub quality: &'static str,
    pub video_format: &'static str,
    pub video_quality: &'static str,
    pub compact: bool,
    pub output_dir: String,
    pub auto_po_token: bool,
    pub no_musicbrainz: bool,
    pub sponsorblock: bool,
    pub dry_run: bool,
    pub focused: usize,
    pub editing_text: bool,
}

impl Default for DownloadForm {
    fn default() -> Self {
        Self {
            url: String::new(),
            media_type: "audio",
            playlist: false,
            channel: false,
            codec: "opus",
            quality: "320k",
            video_format: "mp4",
            video_quality: "1080p",
            compact: true,
            output_dir: String::new(),
            auto_po_token: false,
            no_musicbrainz: false,
            sponsorblock: false,
            dry_run: false,
            focused: 0,
            editing_text: false,
        }
    }
}

impl DownloadForm {
    pub fn focused_field(&self) -> DownloadField {
        DownloadField::ALL[self.focused % DownloadField::ALL.len()]
    }

    pub fn to_request(&self) -> DownloadRequest {
        let (codec, quality) = if self.media_type == "video" {
            (self.video_format, self.video_quality)
        } else {
            (self.codec, self.quality)
        };
        DownloadRequest {
            url: self.url.trim().to_string(),
            media_type: self.media_type.to_string(),
            playlist: self.playlist,
            channel: self.channel,
            codec: codec.to_string(),
            quality: quality.to_string(),
            compact: self.compact,
            output_dir: if self.output_dir.trim().is_empty() {
                None
            } else {
                Some(self.output_dir.trim().to_string())
            },
            po_token: None,
            auto_po_token: self.auto_po_token,
            no_musicbrainz: self.no_musicbrainz,
            no_alerts: false,
            sponsorblock: self.sponsorblock,
            dry_run: self.dry_run,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YaziTarget {
    DownloadOutputDir,
    AboutField(usize),
    MoveModal,
}

#[derive(Debug, Clone, Default)]
pub struct TabCompletionState {
    pub candidates: Vec<String>,
    pub index: usize,
}

pub struct PreviewPlayer {
    pub video_id: String,
    pub title: String,
    pub child: std::process::Child,
}

impl Drop for PreviewPlayer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct AppState {
    pub tab: Tab,
    pub theme: Theme,
    pub backend_label: String,
    pub should_quit: bool,

    pub download: DownloadForm,
    pub info_preview: Option<String>,
    pub download_scroll: u16,

    pub history: Vec<HistoryItem>,
    pub deleted: Vec<DeletedItem>,
    pub show_deleted: bool,
    pub library_filter: LibraryFilter,
    pub library_search: String,
    pub searching_library: bool,
    pub library_selected: usize,
    pub library_marked: HashSet<String>,
    pub library_inspector: Option<(String, String)>,
    pub show_cover_art: bool,
    pub image_picker: Picker,
    pub cover_art_state: Option<(String, StatefulProtocol)>,

    pub maintenance_selected: usize,
    pub maintenance_dry_run: bool,
    pub maintenance_output: Option<String>,
    pub maintenance_scroll: u16,

    pub doctor: Option<DoctorInfo>,
    pub task_history: Vec<TaskSummary>,
    pub backups: Vec<BackupEntry>,
    pub backup_selected: usize,
    pub log_paths: (String, String),
    pub log_tail: String,
    pub about_scroll: u16,
    pub about_selected: usize,
    pub about_editing: bool,
    pub backend_mode: String,
    pub env_paths: [String; 4],
    pub env_ytdlp: [String; 2],
    pub env_sponsorblock: String,
    pub env_cookies_browser: String,
    pub env_cookies_file: String,
    pub env_po_token: String,
    pub env_backup_keep: String,
    pub env_no_alerts: bool,
    pub env_auto_sync_lyrics: bool,
    pub env_concurrent_jobs: String,
    pub auto_paste_clipboard: bool,
    pub library_sort: &'static str,
    pub default_hard_delete: bool,
    pub persist_download_dry_run: bool,
    pub pending_yazi_pick: Option<YaziTarget>,
    pub tab_completion: Option<TabCompletionState>,
    pub preview_player: Option<PreviewPlayer>,

    pub status: TaskStatus,
    pub banner: Option<String>,
    pub modal: Option<Modal>,
}

impl AppState {
    pub fn new(theme_id: ThemeId, backend_label: String) -> Self {
        Self {
            tab: Tab::Download,
            theme: Theme::from_id(theme_id),
            backend_label,
            should_quit: false,
            download: DownloadForm::default(),
            info_preview: None,
            download_scroll: 0,
            history: Vec::new(),
            deleted: Vec::new(),
            show_deleted: false,
            library_filter: LibraryFilter::All,
            library_search: String::new(),
            searching_library: false,
            library_selected: 0,
            library_marked: HashSet::new(),
            library_inspector: None,
            show_cover_art: false,
            image_picker: Picker::from_fontsize((8, 16)),
            cover_art_state: None,
            maintenance_selected: 0,
            maintenance_dry_run: true,
            maintenance_output: None,
            maintenance_scroll: 0,
            doctor: None,
            task_history: Vec::new(),
            backups: Vec::new(),
            backup_selected: 0,
            log_paths: (String::new(), String::new()),
            log_tail: String::new(),
            about_scroll: 0,
            about_selected: 0,
            about_editing: false,
            backend_mode: "rust".to_string(),
            env_paths: [String::new(), String::new(), String::new(), String::new()],
            env_ytdlp: [String::new(), String::new()],
            env_sponsorblock: String::new(),
            env_cookies_browser: String::new(),
            env_cookies_file: String::new(),
            env_po_token: String::new(),
            env_backup_keep: String::new(),
            env_no_alerts: false,
            env_auto_sync_lyrics: false,
            env_concurrent_jobs: String::new(),
            auto_paste_clipboard: true,
            library_sort: "newest",
            default_hard_delete: true,
            persist_download_dry_run: false,
            pending_yazi_pick: None,
            tab_completion: None,
            preview_player: None,
            status: TaskStatus::default(),
            banner: None,
            modal: None,
        }
    }

    pub fn set_theme(&mut self, id: ThemeId) {
        self.theme = Theme::from_id(id);
        self.banner = Some(format!("Theme switched to {}", id.label()));
    }

    pub fn filtered_history(&self) -> Vec<&HistoryItem> {
        let q = self.library_search.trim().to_ascii_lowercase();
        let mut items: Vec<&HistoryItem> = self
            .history
            .iter()
            .filter(|item| match self.library_filter {
                LibraryFilter::All => true,
                LibraryFilter::Audio => item.media_kind == "audio",
                LibraryFilter::Video => item.media_kind == "video",
                LibraryFilter::Missing => item.status != "present",
            })
            .filter(|item| {
                q.is_empty()
                    || item.title.to_ascii_lowercase().contains(&q)
                    || item.video_id.to_ascii_lowercase().contains(&q)
            })
            .collect();
        match self.library_sort {
            "title" => items.sort_by_key(|i| i.title.to_ascii_lowercase()),
            "artist" => items.sort_by_key(|i| {
                let artist = i.title.split(" - ").next().unwrap_or(&i.title);
                (artist.to_ascii_lowercase(), i.title.to_ascii_lowercase())
            }),
            _ => {}
        }
        items
    }

    pub fn selected_history_item(&self) -> Option<&HistoryItem> {
        let items = self.filtered_history();
        if items.is_empty() {
            None
        } else {
            items.get(self.library_selected.min(items.len() - 1)).copied()
        }
    }
}
