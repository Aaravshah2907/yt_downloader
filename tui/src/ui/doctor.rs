use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: Rect, app: &AppState) {
    let t = &app.theme;
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(9), Constraint::Min(6)])
        .split(area);

    let doc_text = if let Some(d) = &app.doctor {
        format!(
            "yt-dlp: {} | ffmpeg: {} | ffprobe: {} | deno: {} | yazi: {}\nAudio Dir: {} (writable={})\nVideo Dir: {} (writable={})\nOut Log:   {}\nErr Log:   {}",
            d.ytdlp.as_deref().unwrap_or("missing"),
            d.ffmpeg.as_deref().unwrap_or("missing"),
            d.ffprobe.as_deref().unwrap_or("missing"),
            d.deno.as_deref().unwrap_or("missing"),
            d.yazi.as_deref().unwrap_or("missing"),
            d.audio_dir,
            d.audio_writable,
            d.video_dir,
            d.video_writable,
            app.log_paths.0,
            app.log_paths.1,
        )
    } else {
        "Loading --doctor diagnostics... Press [R] to refresh.".to_string()
    };

    let doc_block = Block::default()
        .title(" System Health (--doctor)  [R] Refresh  [u] Update yt-dlp ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(Paragraph::new(doc_text).wrap(Wrap { trim: false }).block(doc_block), rows[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(rows[1]);

    // Backups list
    let backup_items: Vec<ListItem> = app
        .backups
        .iter()
        .map(|b| ListItem::new(format!("{}  ({} B)", b.name, b.size)))
        .collect();
    let mut b_state = ListState::default();
    if !backup_items.is_empty() {
        b_state.select(Some(app.backup_selected.min(backup_items.len() - 1)));
    }
    let backup_list = List::new(backup_items)
        .block(
            Block::default()
                .title(format!(" .pyytdl_backups ({})  [b] Restore  [C] Clean(keep 2)  [D] Delete ", app.backups.len()))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focus))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary)),
        )
        .highlight_style(Style::default().bg(t.bg_highlight).fg(t.accent).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(backup_list, bottom[0], &mut b_state);

    // Recent Tasks + Log Tail
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(bottom[1]);

    let task_lines: String = if app.task_history.is_empty() {
        "No recent GUI/TUI tasks yet.".to_string()
    } else {
        app.task_history
            .iter()
            .take(10)
            .map(|tk| {
                format!(
                    "[{}] {} ({})",
                    tk.status.as_deref().unwrap_or("?"),
                    tk.operation.as_deref().unwrap_or("task"),
                    tk.id
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let task_block = Block::default()
        .title(" Recent Tasks ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(Paragraph::new(task_lines).wrap(Wrap { trim: false }).block(task_block), right[0]);

    let log_text = if app.log_tail.is_empty() {
        "No log lines yet.".to_string()
    } else {
        app.log_tail.clone()
    };
    let log_block = Block::default()
        .title(" Live Logs (tui.out.log / tui.err.log) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(Paragraph::new(log_text).wrap(Wrap { trim: false }).block(log_block), right[1]);
}
