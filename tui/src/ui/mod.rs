pub mod about;
pub mod doctor;
pub mod download;
pub mod library;
pub mod maintenance;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::Frame;

use crate::app::{AppState, Modal, Tab};
use crate::theme::ThemeId;

pub fn render(frame: &mut Frame, app: &mut AppState) {
    let t = app.theme;
    let size = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(t.bg_base)), size);

    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(size);

    // Header / Tabs
    let titles: Vec<Line> = Tab::ALL
        .iter()
        .map(|tab| Line::from(Span::raw(format!(" {} ", tab.title()))))
        .collect();
    let selected_idx = Tab::ALL.iter().position(|x| *x == app.tab).unwrap_or(0);
    let tabs = Tabs::new(titles)
        .block(
            Block::default()
                .title(format!(" pyytdl-tui  |  Backend: {}  |  Theme: {} ", app.backend_label, app.theme.id.label()))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary)),
        )
        .select(selected_idx)
        .highlight_style(Style::default().fg(t.bg_base).bg(t.accent).add_modifier(Modifier::BOLD));
    frame.render_widget(tabs, layout[0]);

    // Active Screen
    match app.tab {
        Tab::Download => download::render(frame, layout[1], app),
        Tab::Library => library::render(frame, layout[1], app),
        Tab::Maintenance => maintenance::render(frame, layout[1], app),
        Tab::Doctor => doctor::render(frame, layout[1], app),
        Tab::About => about::render(frame, layout[1], app),
    }

    // Footer & Banner
    let banner = app.banner.as_deref().unwrap_or("");
    let footer_text = Line::from(vec![
        Span::styled(" [1-5] Tabs  [Tab] Next  [T] Theme  [?] Help  [x] Cancel  [q] Quit ", Style::default().fg(t.text_muted)),
        Span::styled(if banner.is_empty() { String::new() } else { format!(" | {banner}") }, Style::default().fg(t.warning)),
    ]);
    frame.render_widget(
        Paragraph::new(footer_text).style(Style::default().bg(t.bg_base).fg(t.text_primary)),
        layout[2],
    );

    if let Some(modal) = app.modal.clone() {
        render_modal(frame, size, app, &modal);
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(v[1])[1]
}

fn render_modal(frame: &mut Frame, area: Rect, app: &AppState, modal: &Modal) {
    let t = &app.theme;
    match modal {
        Modal::ThemePicker { selected } => {
            let popup = centered_rect(52, 65, area);
            frame.render_widget(Clear, popup);
            let items: Vec<ListItem> = ThemeId::ALL
                .iter()
                .map(|id| ListItem::new(format!("  {}", id.label())))
                .collect();
            let mut state = ListState::default();
            state.select(Some((*selected).min(items.len() - 1)));
            let list = List::new(items)
                .block(
                    Block::default()
                        .title(" Select Theme  [↑/↓] Preview/Move  [Enter] Apply  [Esc] Close ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(t.accent))
                        .style(Style::default().bg(t.bg_surface).fg(t.text_primary)),
                )
                .highlight_style(Style::default().bg(t.bg_highlight).fg(t.accent).add_modifier(Modifier::BOLD))
                .highlight_symbol("▶ ");
            frame.render_stateful_widget(list, popup, &mut state);
        }
        Modal::Help => {
            let popup = centered_rect(64, 65, area);
            frame.render_widget(Clear, popup);
            let help = "\
Global:
  1-4 / Tab / Shift+Tab : Switch tabs
  T                     : Open Theme Picker (Sylphrena, Cosmere, ANSI-16, Tokyo Night, Catppuccin, Solarized...)
  x                     : Cancel active download / task
  ?                     : Toggle this help
  q / Ctrl+C            : Quit

Download Tab:
  ↑/↓                   : Move between form fields
  Enter / Space         : Edit text field or cycle option
  s                     : Start download
  i                     : Preview URL metadata (--info)

Library Tab:
  ↑/↓                   : Select entry
  /                     : Search by title or video ID
  f                     : Cycle filter (all / audio / video / missing)
  t                     : Toggle Active History / Deleted Audit
  r / s / c / e / d     : Redownload / Subtitles / Cover Art / Edit Title / Delete
  R                     : Refresh list";
            let block = Block::default()
                .title(" Keybindings  [Esc/Enter] Close ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.accent))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(help).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::Prompt { question, input } => {
            let popup = centered_rect(60, 28, area);
            frame.render_widget(Clear, popup);
            let text = format!("{question}\n\n> {input}_\n\n[Enter] Submit  [Esc] Dismiss");
            let block = Block::default()
                .title(" Backend Prompt ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.warning))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::ConfirmDelete { video_ids, title, delete_files } => {
            let popup = centered_rect(58, 30, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "Delete '{title}' ({} item(s))?\n\nDelete media files from disk: {}  [Space to toggle]\n\n[y / Enter] Confirm Delete  [n / Esc] Cancel",
                video_ids.len(),
                if *delete_files { "YES" } else { "NO (history only)" }
            );
            let block = Block::default()
                .title(" Confirm Delete ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.danger))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::ConfirmDeleteBackup { name, path, .. } => {
            let popup = centered_rect(64, 28, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "Permanently delete backup:\n  {name}\n  ({path})\n\n[y / Enter] Delete  [n / Esc] Cancel"
            );
            let block = Block::default()
                .title(" Delete Backup File ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.danger))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::DuplicateWarning { title, path, .. } => {
            let popup = centered_rect(64, 30, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "Already downloaded on disk:\n  {title}\n  {path}\n\n[r / Enter] Download anyway  [Esc] Cancel"
            );
            let block = Block::default()
                .title(" Duplicate Track Detected ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.warning))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::ConfirmRestore { backup_name, target_path, .. } => {
            let popup = centered_rect(64, 30, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "Restore backup:\n  {backup_name}\n\nOverwrite target:\n  {target_path}\n\n[y / Enter] Confirm Restore  [n / Esc] Cancel"
            );
            let block = Block::default()
                .title(" Confirm Backup Restore ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.warning))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::ConfirmMaintenance { label, preview, .. } => {
            let popup = centered_rect(64, 32, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "Dry-Run is OFF. Ready to apply '{label}':\n\n{preview}\n\nBackups will be saved to .pyytdl_backups.\n[y / Enter] Proceed  [n / Esc] Cancel"
            );
            let block = Block::default()
                .title(" Confirm Maintenance Apply ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.warning))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::PlaylistChoice { url, .. } => {
            let popup = centered_rect(64, 28, area);
            frame.render_widget(Clear, popup);
            let text = format!(
                "This YouTube URL contains both a video ID and a playlist:\n  {url}\n\n[s] Single track only  |  [p] Whole playlist  |  [Esc] Cancel"
            );
            let block = Block::default()
                .title(" Single Track or Playlist? ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.accent))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
        Modal::EditTags { fields, focused, .. } => {
            let popup = centered_rect(66, 52, area);
            frame.render_widget(Clear, popup);
            let lines: Vec<Line> = fields
                .iter()
                .enumerate()
                .map(|(i, (k, v))| {
                    let active = i == *focused;
                    let prefix = if active { "▶ " } else { "  " };
                    let cursor = if active { "_" } else { "" };
                    let k_style = if active {
                        Style::default().fg(t.accent).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(t.text_muted)
                    };
                    let v_style = if active {
                        Style::default().fg(t.text_primary).bg(t.bg_highlight)
                    } else {
                        Style::default().fg(t.text_primary)
                    };
                    Line::from(vec![
                        Span::styled(prefix, k_style),
                        Span::styled(format!("{k:<14} "), k_style),
                        Span::styled(format!("{v}{cursor}"), v_style),
                    ])
                })
                .collect();
            let block = Block::default()
                .title(" Edit Audio Tags  [↑/↓] Field  [Enter] Save  [Esc] Cancel ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.accent))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(lines).block(block), popup);
        }
        Modal::TextInput { title, input, .. } => {
            let popup = centered_rect(60, 26, area);
            frame.render_widget(Clear, popup);
            let text = format!("> {input}_\n\n[Enter] Submit  [Esc] Cancel");
            let block = Block::default()
                .title(format!(" {title} "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.accent))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), popup);
        }
    }
}
