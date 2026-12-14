use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::AppState;
use crate::config::{default_config_path, default_env_path, ConfigKind, CONFIG_FIELDS};

pub fn render(frame: &mut Frame, area: Rect, app: &AppState) {
    let t = &app.theme;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(area);

    let left = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(11),
            Constraint::Length(7),
            Constraint::Min(5),
        ])
        .split(cols[0]);

    // 1. App & Environment Overview
    let env_path = default_env_path();
    let data_dir = crate::config::default_data_dir();
    let overview = format!(
        "Version:  pyytdl-tui / ruytdl v{}\nBackend:  {}\nTheme:    {}\nConfig:   {}\nEnv File: {}\nData DBs: {}\nOut Log:  {}\nErr Log:  {}",
        env!("CARGO_PKG_VERSION"),
        app.backend_label,
        app.theme.id.label(),
        default_config_path().display(),
        env_path.display(),
        data_dir.display(),
        app.log_paths.0,
        app.log_paths.1,
    );
    let overview_block = Block::default()
        .title(" App & Environment ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border_focus))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(
        Paragraph::new(overview).wrap(Wrap { trim: false }).block(overview_block),
        left[0],
    );

    // 2. Live Library & Backup Stats
    let total = app.history.len();
    let audio_cnt = app.history.iter().filter(|h| h.media_kind == "audio").count();
    let video_cnt = app.history.iter().filter(|h| h.media_kind == "video").count();
    let present_cnt = app.history.iter().filter(|h| h.status == "present").count();
    let missing_cnt = total.saturating_sub(present_cnt);
    let bak_bytes: u64 = app.backups.iter().map(|b| b.size).sum();
    let bak_mb = bak_bytes as f64 / (1024.0 * 1024.0);

    let stats = format!(
        "Tracked:  {total} total ({audio_cnt} audio, {video_cnt} video)\nOn Disk:  {present_cnt} present, {missing_cnt} missing\nDeleted:  {} audit record(s)\nBackups:  {} file(s) in .pyytdl_backups ({bak_mb:.2} MB)",
        app.deleted.len(),
        app.backups.len(),
    );
    let stats_block = Block::default()
        .title(" Live Library & Backups ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(
        Paragraph::new(stats).wrap(Wrap { trim: false }).block(stats_block),
        left[1],
    );

    // 3. Active Theme Palette Swatches
    let swatches = vec![
        Line::from(vec![
            Span::styled("██ ", Style::default().fg(t.accent)),
            Span::styled("Accent       ", Style::default().fg(t.text_primary)),
            Span::styled("██ ", Style::default().fg(t.secondary)),
            Span::styled("Secondary", Style::default().fg(t.text_primary)),
        ]),
        Line::from(vec![
            Span::styled("██ ", Style::default().fg(t.success)),
            Span::styled("Success      ", Style::default().fg(t.text_primary)),
            Span::styled("██ ", Style::default().fg(t.warning)),
            Span::styled("Warning", Style::default().fg(t.text_primary)),
        ]),
        Line::from(vec![
            Span::styled("██ ", Style::default().fg(t.danger)),
            Span::styled("Danger       ", Style::default().fg(t.text_primary)),
            Span::styled("██ ", Style::default().fg(t.text_muted)),
            Span::styled("Muted", Style::default().fg(t.text_primary)),
        ]),
    ];
    let palette_block = Block::default()
        .title(" Active Theme Palette  [T] Switch ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(Paragraph::new(swatches).block(palette_block), left[2]);

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
        .split(cols[1]);

    // 4. Data-driven Settings Editor (config.json + shared env)
    let items: Vec<ListItem> = CONFIG_FIELDS
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let selected = i == app.about_selected;
            let raw = (f.get)(app);
            let val = if raw.is_empty() {
                "(default/unset)".to_string()
            } else {
                raw
            };
            let edit_suffix = if selected && app.about_editing && f.kind == ConfigKind::Text {
                "_"
            } else {
                ""
            };
            let mut row_style = Style::default().fg(t.text_primary);
            if selected {
                row_style = row_style.bg(t.bg_highlight).add_modifier(Modifier::BOLD);
            }
            let badge_color = if f.source == "env" { t.secondary } else { t.accent };
            let val_color = if selected && app.about_editing {
                t.warning
            } else {
                t.success
            };
            ListItem::new(Line::from(vec![
                Span::styled(if selected { "▸ " } else { "  " }, Style::default().fg(t.accent)),
                Span::styled(format!("[{:<8}] ", f.section), Style::default().fg(badge_color)),
                Span::styled(format!("{:<24} ", f.label), row_style),
                Span::styled(format!("{val}{edit_suffix}"), Style::default().fg(val_color)),
            ]))
            .style(if selected {
                Style::default().bg(t.bg_highlight)
            } else {
                Style::default()
            })
        })
        .collect();

    let settings_title = if app.about_editing {
        " Settings [EDITING: Tab:Complete  Ctrl+Y:Yazi  Enter/Esc done] "
    } else {
        " Settings  [↑/↓] Select  [Enter/Space/←/→] Edit  [y] Yazi "
    };
    let settings_block = Block::default()
        .title(settings_title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if app.about_editing {
            t.warning
        } else {
            t.border_focus
        }))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    let mut list_state = ListState::default().with_selected(Some(
        app.about_selected.min(CONFIG_FIELDS.len().saturating_sub(1)),
    ));
    frame.render_stateful_widget(
        List::new(items).block(settings_block),
        right[0],
        &mut list_state,
    );

    // 5. Scrollable CLI & TUI Cheat-Sheet
    let cheat = "\
ruytdl CLI Subcommands:
  ruytdl -a|-v [-p|-c] <url>        Download audio or video (single/playlist/channel)
  ruytdl -b <file>                  Batch download URLs from a text file
  ruytdl --info <url>               Preview metadata JSON without downloading
  ruytdl --tui [--theme <name>]     Launch Ratatui TUI dashboard
  ruytdl --web [--port 8080]        Launch native Rust Web GUI
  ruytdl --list-history [--json]    List tracked entries (--search-history, --filter)
  ruytdl --list-deleted [--json]    List deleted_history.json audit records
  ruytdl --backfill-covers [--force] Fetch & square-pad cover art for audio files
  ruytdl --track-untracked          Add untracked audio/video files to history
  ruytdl --redownload-all           Rebuild tracked library (retains backups)
  ruytdl --optimize-library         Convert MP3/M4A to 128k Opus (preserves cover art)
  ruytdl --sync-lyrics              Fetch .lrc lyrics from lrclib.net
  ruytdl --backfill-tags            Fill missing genre & comment tags
  ruytdl --review-metadata          MusicBrainz + manual metadata review
  ruytdl --repair-history           Fix stale MP3/M4A paths when Opus exists
  ruytdl --prune-history            Remove missing/tiny entries (retains backups)
  ruytdl --clean-backups --keep N   Prune old files in .pyytdl_backups
  ruytdl --doctor                   Check dependencies, dirs, and backups

TUI Keybindings:
  1-5 / Tab / Click                 Switch tabs (Download, Library, Maintenance, Doctor, About)
  T / ? / x / q                     Theme picker / Help / Cancel active job / Quit
  [Download]  v / s / i             Paste clipboard URL / Start download / Preview info
  [Library]   / / f / t / Space     Search / Filter / Deleted toggle / Multi-select mark
  [Library]   a / e / c / s / r / d Toggle cover art / Edit tags / Cover / Subs / Redl / Del
  [Library]   o / P                 Reveal in Finder / Queue & play in mpc
  [Doctor]    b / C / D / u / R     Restore backup / Clean(keep 2) / Delete / yt-dlp -U / Refresh
  [About]     ↑/↓ / Enter / PgUp/Dn Select & edit settings / Scroll CLI reference";

    let cheat_block = Block::default()
        .title(" CLI & TUI Reference  [PgUp/PgDn] Scroll ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(
        Paragraph::new(cheat)
            .wrap(Wrap { trim: false })
            .scroll((app.about_scroll, 0))
            .block(cheat_block),
        right[1],
    );
}
