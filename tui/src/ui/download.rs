use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{AppState, DownloadField};

pub fn render(frame: &mut Frame, area: Rect, app: &AppState) {
    let t = &app.theme;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(area);

    // Left: Download Form
    let form = &app.download;
    let mode_label = if form.playlist {
        "Playlist (-p)"
    } else if form.channel {
        "Channel (-c)"
    } else {
        "Single URL"
    };

    let (fmt_label, fmt_val, q_label, q_val) = if form.media_type == "video" {
        ("Video Format", form.video_format, "Video Quality", form.video_quality)
    } else {
        ("Audio Format", form.codec, "Audio Quality", form.quality)
    };
    let rows = [
        (DownloadField::Url, "URL", if form.url.is_empty() { "<press Enter to type YouTube URL>" } else { &form.url }),
        (DownloadField::MediaType, "Media Type", form.media_type),
        (DownloadField::Mode, "Mode", mode_label),
        (DownloadField::Codec, fmt_label, fmt_val),
        (DownloadField::Quality, q_label, q_val),
        (DownloadField::Compact, "Compact Opus", if form.compact { "ON" } else { "OFF (--no-compact)" }),
        (DownloadField::OutputDir, "Output Dir (-o)", if form.output_dir.is_empty() { "<default>" } else { &form.output_dir }),
        (DownloadField::AutoPoToken, "Auto PO Token", if form.auto_po_token { "ON" } else { "OFF" }),
        (DownloadField::NoMusicBrainz, "Skip MusicBrainz", if form.no_musicbrainz { "ON (--no-musicbrainz)" } else { "OFF" }),
        (DownloadField::SponsorBlock, "SponsorBlock", if form.sponsorblock { "ON (--sponsorblock)" } else { "OFF" }),
        (DownloadField::DryRun, "Dry Run", if form.dry_run { "ON (--dry-run)" } else { "OFF" }),
    ];

    let mut lines: Vec<Line> = rows
        .iter()
        .map(|(field, label, val)| {
            let is_focused = form.focused_field() == *field;
            let prefix = if is_focused { "▶ " } else { "  " };
            let edit_hint = if is_focused && form.editing_text {
                if *field == DownloadField::OutputDir {
                    " [Tab:Complete  Ctrl+Y:Yazi  Enter/Esc]"
                } else {
                    " [typing... Enter/Esc]"
                }
            } else {
                ""
            };
            let label_style = if is_focused {
                Style::default().fg(t.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.text_muted)
            };
            let val_style = if is_focused {
                Style::default().fg(t.text_primary).bg(t.bg_highlight)
            } else {
                Style::default().fg(t.text_primary)
            };
            Line::from(vec![
                Span::styled(prefix, label_style),
                Span::styled(format!("{label:<18} "), label_style),
                Span::styled(format!("{val}{edit_hint}"), val_style),
            ])
        })
        .collect();
    lines.push(Line::from(""));
    if form.dry_run {
        lines.push(Line::from(Span::styled(
            "  [DRY-RUN] Preview only — no files will be saved",
            Style::default().fg(t.warning).add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(Span::styled(
        "  Keys: [Enter] Edit  [y] Yazi  [Tab] Complete  [v] Paste  [i] Info  [s] Start",
        Style::default().fg(t.text_muted),
    )));

    let form_title = if form.dry_run {
        " Download Form [DRY-RUN] "
    } else {
        " Download Form "
    };
    let form_block = Block::default()
        .title(form_title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if form.dry_run { t.warning } else { t.border_focus }))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(form_block), cols[0]);

    // Right: Progress + Live Output / Info Preview
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(5), Constraint::Min(6)])
        .split(cols[1]);

    let pct = app.status.percent.unwrap_or(0.0).clamp(0.0, 100.0);
    let status_msg = app
        .status
        .message
        .as_deref()
        .or(app.status.status.as_deref())
        .unwrap_or("Idle");
    let title = app.status.title.as_deref().unwrap_or("No active job");
    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(format!(" Active Job: {title} "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if app.status.active { t.accent } else { t.border }))
                .style(Style::default().bg(t.bg_surface)),
        )
        .gauge_style(Style::default().fg(t.accent).bg(t.bg_highlight))
        .percent(pct.round() as u16)
        .label(format!("{pct:.1}% — {status_msg}"));
    frame.render_widget(gauge, right[0]);

    let show_info = !app.status.active && app.info_preview.is_some();
    let log_text = if show_info {
        app.info_preview.clone().unwrap_or_default()
    } else if let Some(out) = &app.status.output {
        out.clone()
    } else if let Some(err) = &app.status.error {
        format!("Error: {err}")
    } else {
        "Press [i] to preview metadata (--info) or [s] to start downloading.\n\nUse [x] anytime to cancel an active job.".to_string()
    };

    let output_block = Block::default()
        .title(" Output / Info Preview  [PgUp/PgDn] Scroll ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    let scroll_y = if app.status.active && !show_info && app.download_scroll == 0 {
        let inner_h = right[1].height.saturating_sub(2) as usize;
        log_text.lines().count().saturating_sub(inner_h) as u16
    } else {
        app.download_scroll
    };
    frame.render_widget(
        Paragraph::new(log_text)
            .wrap(Wrap { trim: false })
            .scroll((scroll_y, 0))
            .block(output_block),
        right[1],
    );
}
