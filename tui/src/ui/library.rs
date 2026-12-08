use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use ratatui_image::StatefulImage;

use crate::app::AppState;

pub fn render(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let t = &app.theme;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);

    let left_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(cols[0]);

    // Filter / Search bar
    let mode = if app.show_deleted { "DELETED AUDIT" } else { "ACTIVE HISTORY" };
    let search_cursor = if app.searching_library { "_" } else { "" };
    let filter_line = Line::from(vec![
        Span::styled(format!(" {mode} "), Style::default().fg(t.bg_base).bg(t.accent).add_modifier(Modifier::BOLD)),
        Span::styled(format!("  Filter [f]: {}  ", app.library_filter.label()), Style::default().fg(t.warning)),
        Span::styled(format!("Search [/]: {}{}", app.library_search, search_cursor), Style::default().fg(t.text_primary)),
    ]);
    let search_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if app.searching_library { t.border_focus } else { t.border }))
        .style(Style::default().bg(t.bg_surface));
    frame.render_widget(Paragraph::new(filter_line).block(search_block), left_chunks[0]);

    // List
    if app.show_deleted {
        let items: Vec<ListItem> = app
            .deleted
            .iter()
            .map(|d| {
                let id = d.video_id.as_deref().unwrap_or("-");
                ListItem::new(format!("[{}] {} ({})", d.media_kind, d.title, id))
            })
            .collect();
        let mut state = ListState::default();
        if !items.is_empty() {
            state.select(Some(app.library_selected.min(items.len() - 1)));
        }
        let list = List::new(items)
            .block(
                Block::default()
                    .title(format!(" Deleted Entries ({}) ", app.deleted.len()))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(t.border_focus))
                    .style(Style::default().bg(t.bg_surface).fg(t.text_primary)),
            )
            .highlight_style(Style::default().bg(t.bg_highlight).fg(t.accent).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(list, left_chunks[1], &mut state);
    } else {
        let filtered = app.filtered_history();
        let items: Vec<ListItem> = filtered
            .iter()
            .map(|h| {
                let badge = if h.status == "present" { "●" } else { "○" };
                let mark = if app.library_marked.contains(&h.video_id) { "[*] " } else { "" };
                let color = if h.status == "present" { t.success } else { t.danger };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{badge} "), Style::default().fg(color)),
                    Span::styled(mark, Style::default().fg(t.warning).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("[{}] ", h.media_kind), Style::default().fg(t.text_muted)),
                    Span::styled(&h.title, Style::default().fg(t.text_primary)),
                ]))
            })
            .collect();
        let mut state = ListState::default();
        if !items.is_empty() {
            state.select(Some(app.library_selected.min(items.len() - 1)));
        }
        let list = List::new(items)
            .block(
                Block::default()
                    .title(format!(
                        " Tracked Library ({} | marked={})  [Space] Mark  [A] Clear ",
                        filtered.len(),
                        app.library_marked.len()
                    ))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(t.border_focus))
                    .style(Style::default().bg(t.bg_surface)),
            )
            .highlight_style(Style::default().bg(t.bg_highlight).fg(t.accent).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(list, left_chunks[1], &mut state);
    }

    // Right: Details & Actions (or native Cover Art Preview when [a] toggled)
    if app.show_cover_art && !app.show_deleted {
        let title = app
            .selected_history_item()
            .map(|i| i.title.clone())
            .unwrap_or_default();
        let selected_id = app.selected_history_item().map(|i| i.video_id.clone());
        let has_matching = selected_id
            .as_ref()
            .zip(app.cover_art_state.as_ref())
            .map(|(sid, (cid, _))| sid == cid)
            .unwrap_or(false);

        if has_matching {
            let art_block = Block::default()
                .title(format!(" Cover Art: {title}  [a] Track Info "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focus))
                .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
            let inner = art_block.inner(cols[1]);
            frame.render_widget(art_block, cols[1]);
            if let Some((_, proto)) = app.cover_art_state.as_mut() {
                frame.render_stateful_widget(StatefulImage::default(), inner, proto);
            }
            return;
        }
        let empty_art = "No embedded cover art or poster found.\n\nPress [c] to fetch cover art, or [a] to return to Track Info.";
        let art_block = Block::default()
            .title(" Cover Art  [a] Track Info ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(t.border))
            .style(Style::default().bg(t.bg_surface).fg(t.text_muted));
        frame.render_widget(
            Paragraph::new(empty_art).wrap(Wrap { trim: false }).block(art_block),
            cols[1],
        );
        return;
    }

    let detail_text = if app.show_deleted {
        if let Some(d) = app.deleted.get(app.library_selected) {
            format!(
                "Title:   {}\nID:      {}\nKind:    {}\nReason:  {}\nDeleted: {}\nPath:    {}\n\nPress [t] to return to active library.",
                d.title,
                d.video_id.as_deref().unwrap_or("-"),
                d.media_kind,
                d.reason,
                d.deleted_at.as_deref().unwrap_or("-"),
                d.primary_file.as_deref().unwrap_or("-")
            )
        } else {
            "No deleted entries recorded.".to_string()
        }
    } else if let Some(item) = app.selected_history_item() {
        let tags_block = app
            .library_inspector
            .as_ref()
            .filter(|(vid, _)| vid == &item.video_id)
            .map(|(_, info)| format!("\n{info}\n"))
            .unwrap_or_default();
        let playing_line = app
            .preview_player
            .as_ref()
            .map(|p| format!("\nPreview: ▶ {} ([p] stop)\n", p.title))
            .unwrap_or_default();
        format!(
            "Title:   {}\nID:      {}\nKind:    {}\nStatus:  {}\nDate:    {}\nURL:     {}\nPath:    {}{}{}\n\nActions (applies to {}):\n  [a] Toggle Cover Art\n  [p] Preview Audio (ffplay)\n  [r] Redownload (--redownload)\n  [s] Subtitles (--download-subs)\n  [c] Cover Art (--redownload-cover)\n  [e] Edit Tags (multi-field)\n  [m] Move File & Update History\n  [o] Reveal in Finder\n  [P] Play / Queue in mpc\n  [d] Delete (--delete)\n  [t] Toggle Deleted History\n  [R] Refresh List",
            item.title,
            item.video_id,
            item.media_kind,
            item.status,
            item.downloaded_at.as_deref().unwrap_or("-"),
            item.webpage_url.as_deref().unwrap_or("-"),
            item.primary_file.as_deref().unwrap_or("-"),
            tags_block,
            playing_line,
            if app.library_marked.is_empty() {
                "selected".to_string()
            } else {
                format!("{} marked", app.library_marked.len())
            }
        )
    } else {
        "No matching entries. Press [R] to refresh.".to_string()
    };

    let detail_block = Block::default()
        .title(" Entry Details & Actions  [a] Cover Art ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(
        Paragraph::new(detail_text).wrap(Wrap { trim: false }).block(detail_block),
        cols[1],
    );
}
