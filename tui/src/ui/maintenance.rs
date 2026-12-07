use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{AppState, MAINTENANCE_OPS};

pub fn render(frame: &mut Frame, area: Rect, app: &AppState) {
    let t = &app.theme;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
        .split(area);

    let items: Vec<ListItem> = MAINTENANCE_OPS
        .iter()
        .map(|op| {
            ListItem::new(Line::from(vec![
                Span::styled(format!("{:<18} ", op.label), Style::default().fg(t.text_primary)),
                Span::styled(op.cli_flag, Style::default().fg(t.secondary)),
            ]))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.maintenance_selected.min(MAINTENANCE_OPS.len() - 1)));

    let dry_badge = if app.maintenance_dry_run { "DRY-RUN ON" } else { "APPLY MODE" };
    let list = List::new(items)
        .block(
            Block::default()
                .title(format!(" Maintenance Tasks ({dry_badge})  [Space] Dry-Run  [Enter] Run "))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.border_focus))
                .style(Style::default().bg(t.bg_surface)),
        )
        .highlight_style(Style::default().bg(t.bg_highlight).fg(t.accent).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(list, cols[0], &mut state);

    let selected_op = &MAINTENANCE_OPS[app.maintenance_selected.min(MAINTENANCE_OPS.len() - 1)];
    let live_out = app
        .maintenance_output
        .as_deref()
        .or(app.status.output.as_deref())
        .or(app.status.message.as_deref())
        .unwrap_or("No maintenance output yet.");

    let body = format!(
        "Selected: {} ({})\nDry-Run:  {}\n\n{}\n\n── Live Output ──────────────────────────────────────\n{}",
        selected_op.label,
        selected_op.cli_flag,
        if app.maintenance_dry_run { "Yes (preview only)" } else { "No (writes changes & creates .pyytdl_backups)" },
        selected_op.description,
        live_out
    );

    let detail_block = Block::default()
        .title(" Task Details & Output  [PgUp/PgDn] Scroll ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.border))
        .style(Style::default().bg(t.bg_surface).fg(t.text_primary));
    frame.render_widget(
        Paragraph::new(body)
            .wrap(Wrap { trim: false })
            .scroll((app.maintenance_scroll, 0))
            .block(detail_block),
        cols[1],
    );
}
