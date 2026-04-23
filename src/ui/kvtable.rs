// ---------------------------------------------------------------------------
// ui/kvtable.rs — renders a KeyValue section as a two-column ratatui Table
// ---------------------------------------------------------------------------

use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    text::Span,
    widgets::{Block, Borders, Cell, Row, Table, TableState},
};

use crate::app::App;
use crate::modes::Mode;
use crate::parser::{Section, SectionKind};

/// Draw a `KeyValue` section as a plain two-column table.
///
/// - Left column  (col 0): key   — dim style, visually read-only
/// - Right column (col 1): value — normal / editable style
/// - Cursor always sits on the value column (col 1) of the active row
/// - No header row is displayed
pub fn draw_kvtable(frame: &mut Frame, area: Rect, app: &App, section: &Section) {
    let entries = match &section.kind {
        SectionKind::KeyValue { entries } => entries,
        _ => return, // wrong kind — should never happen
    };

    // -----------------------------------------------------------------------
    // Compute the visible row window so the cursor is always on screen.
    // We subtract 2 for the block border lines.
    // -----------------------------------------------------------------------
    let inner_height = area.height.saturating_sub(2) as usize;
    let inner_height = inner_height.max(1);

    let cursor_row = app.cursor.0;

    // Derive display window from cursor position (stateless).
    let row_offset = compute_row_offset(app.row_offset, cursor_row, inner_height);

    // -----------------------------------------------------------------------
    // Build visual-selection set for fast lookup
    // -----------------------------------------------------------------------
    let visual_cells = build_visual_set(app);

    // -----------------------------------------------------------------------
    // Column widths: key column ~35 % of width; value column fills the rest.
    // -----------------------------------------------------------------------
    let constraints = vec![Constraint::Percentage(35), Constraint::Percentage(65)];

    // -----------------------------------------------------------------------
    // Data rows (only the visible window)
    // -----------------------------------------------------------------------
    let visible_rows: Vec<Row> = entries
        .iter()
        .enumerate()
        .skip(row_offset)
        .take(inner_height)
        .map(|(row_idx, (key, value))| {
            // -----------------------------------------------------------------
            // Key cell (col 0) — always dim, never the active edit target
            // -----------------------------------------------------------------
            let key_style = if visual_cells.contains(&(row_idx, 0)) {
                Style::default()
                    .fg(Color::DarkGray)
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::DIM)
            } else {
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM)
            };
            let key_cell = Cell::from(Span::styled(key.as_str(), key_style));

            // -----------------------------------------------------------------
            // Value cell (col 1) — editable; cursor / visual highlights apply
            // -----------------------------------------------------------------
            let is_cursor_row = row_idx == cursor_row;
            let is_visual_val = visual_cells.contains(&(row_idx, 1));

            let value_style = if is_cursor_row && app.mode != Mode::Visual {
                // Active cursor on this row
                Style::default()
                    .bg(Color::Blue)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            } else if is_cursor_row && app.mode == Mode::Visual {
                Style::default()
                    .bg(Color::LightBlue)
                    .fg(Color::Black)
                    .add_modifier(Modifier::BOLD)
            } else if is_visual_val {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default().fg(Color::White)
            };

            // In Insert mode on the active row, show the insert buffer with a
            // trailing underscore cursor instead of the stored value.
            let display_value = if app.mode == Mode::Insert && is_cursor_row {
                format!("{}_", app.insert_buf)
            } else {
                value.clone()
            };

            let value_cell = Cell::from(display_value).style(value_style);

            Row::new(vec![key_cell, value_cell]).height(1)
        })
        .collect();

    // -----------------------------------------------------------------------
    // Section title in block border
    // -----------------------------------------------------------------------
    let title = format!(" {} ", section.name);
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Gray));

    // -----------------------------------------------------------------------
    // Render with a TableState (row selection used for styling hint)
    // -----------------------------------------------------------------------
    let table_widget = Table::new(visible_rows, constraints)
        .block(block)
        .column_spacing(1);

    let mut state = TableState::default();
    if !entries.is_empty() {
        let visible_cursor = cursor_row.saturating_sub(row_offset);
        state.select(Some(visible_cursor));
    }

    frame.render_stateful_widget(table_widget, area, &mut state);

    // -----------------------------------------------------------------------
    // Scroll indicator (simple line number in top-right corner)
    // -----------------------------------------------------------------------
    if entries.len() > inner_height {
        let total = entries.len();
        let indicator = format!(" {}/{} ", cursor_row + 1, total);
        let ind_width = indicator.len() as u16;
        let x = area.x + area.width.saturating_sub(ind_width + 1);
        let y = area.y;
        if x < area.x + area.width && y < area.y + area.height {
            let scroll_rect = Rect {
                x,
                y,
                width: ind_width,
                height: 1,
            };
            frame.render_widget(
                ratatui::widgets::Paragraph::new(ratatui::text::Line::from(vec![Span::styled(
                    indicator,
                    Style::default().fg(Color::DarkGray),
                )])),
                scroll_rect,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Compute row_offset so that `cursor_row` stays within the visible window.
fn compute_row_offset(current_offset: usize, cursor_row: usize, window: usize) -> usize {
    if cursor_row < current_offset {
        cursor_row
    } else if cursor_row >= current_offset + window {
        cursor_row + 1 - window
    } else {
        current_offset
    }
}

/// Build the set of (row, col) cells that are inside the current visual
/// selection (if any).  For KeyValue sections col is always 1 (the value
/// column) because col 0 is read-only.
fn build_visual_set(app: &App) -> std::collections::HashSet<(usize, usize)> {
    let mut set = std::collections::HashSet::new();
    if app.mode != Mode::Visual {
        return set;
    }
    if let Some((ar, _ac)) = app.visual_anchor {
        let (cr, _cc) = app.cursor;
        let min_r = ar.min(cr);
        let max_r = ar.max(cr);
        // In a KeyValue table, visual selection spans all rows in the range,
        // but only the value column (col 1) — col 0 is never selected.
        for r in min_r..=max_r {
            set.insert((r, 0)); // include key cell for dim-highlight variant
            set.insert((r, 1));
        }
    }
    set
}
