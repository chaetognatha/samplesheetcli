// ---------------------------------------------------------------------------
// ui/statusbar.rs — two-line status bar at the bottom of the screen
// ---------------------------------------------------------------------------

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::app::App;
use crate::modes::Mode;

/// Render the two-line status bar.
///
/// Line 1: `[MODE] section_name  col: <col_name>  <status_msg>`
/// Line 2 (Command mode only): `:<command_buf>`
pub fn draw_statusbar(frame: &mut Frame, area: Rect, app: &App) {
    // -----------------------------------------------------------------------
    // Determine mode label and colour
    // -----------------------------------------------------------------------
    let (mode_label, mode_color) = match app.mode {
        Mode::Normal => ("NORMAL", Color::Green),
        Mode::Insert => ("INSERT", Color::Yellow),
        Mode::Visual => ("VISUAL", Color::Cyan),
        Mode::Command => ("COMMAND", Color::Magenta),
    };

    // -----------------------------------------------------------------------
    // Section name (active visible section)
    // -----------------------------------------------------------------------
    let visible = app.visible_sections();
    let section_name = visible
        .get(app.active_section_idx)
        .map(|(name, _)| *name)
        .unwrap_or("—");

    // -----------------------------------------------------------------------
    // Column name or index
    // -----------------------------------------------------------------------
    let col_label: String = if let Some((_, section)) = visible.get(app.active_section_idx) {
        match &section.kind {
            crate::parser::SectionKind::Table { headers, .. } => {
                let col = app.cursor.1;
                headers
                    .get(col)
                    .cloned()
                    .unwrap_or_else(|| format!("{}", col))
            }
            crate::parser::SectionKind::KeyValue { .. } => match app.cursor.1 {
                0 => "key".to_string(),
                _ => "value".to_string(),
            },
        }
    } else {
        "—".to_string()
    };

    // -----------------------------------------------------------------------
    // Dirty flag
    // -----------------------------------------------------------------------
    let dirty_indicator = if app.dirty { " [+]" } else { "" };

    // -----------------------------------------------------------------------
    // File name
    // -----------------------------------------------------------------------
    let file_name = app
        .file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("?");

    // -----------------------------------------------------------------------
    // Build line 1
    // -----------------------------------------------------------------------
    let mode_span = Span::styled(
        format!(" {} ", mode_label),
        Style::default()
            .fg(Color::Black)
            .bg(mode_color)
            .add_modifier(Modifier::BOLD),
    );

    let file_span = Span::styled(
        format!(" {}{} ", file_name, dirty_indicator),
        Style::default().fg(Color::White).bg(Color::DarkGray),
    );

    let section_span = Span::styled(
        format!(" {} ", section_name),
        Style::default().fg(Color::White),
    );

    let col_span = Span::styled(
        format!("col: {}  ", col_label),
        Style::default().fg(Color::Gray),
    );

    let status_span = Span::styled(app.status_msg.clone(), Style::default().fg(Color::Yellow));

    let line1 = Line::from(vec![
        mode_span,
        file_span,
        Span::raw(" "),
        section_span,
        Span::raw("  "),
        col_span,
        status_span,
    ]);

    // -----------------------------------------------------------------------
    // Build line 2
    // -----------------------------------------------------------------------
    let line2 = if app.mode == Mode::Command {
        Line::from(vec![Span::styled(
            format!(":{}", app.command_buf),
            Style::default().fg(Color::White),
        )])
    } else if app.mode == Mode::Insert {
        // Show the insert buffer as a subtle hint
        Line::from(vec![Span::styled(
            format!(" editing: {}_", app.insert_buf),
            Style::default().fg(Color::DarkGray),
        )])
    } else {
        Line::from(vec![Span::styled(
            " h/j/k/l move  Tab/S-Tab section  i insert  v visual  x cut  y yank  p paste  :w save  :q quit",
            Style::default().fg(Color::DarkGray),
        )])
    };

    // -----------------------------------------------------------------------
    // Render
    // -----------------------------------------------------------------------
    // We have a 2-row area; split manually.
    if area.height >= 1 {
        let row1_area = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(line1), row1_area);
    }

    if area.height >= 2 {
        let row2_area = Rect {
            x: area.x,
            y: area.y + 1,
            width: area.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(line2), row2_area);
    }
}
