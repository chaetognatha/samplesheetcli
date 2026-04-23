// ---------------------------------------------------------------------------
// ui/table.rs — renders a Table section as a ratatui Table widget
// ---------------------------------------------------------------------------

use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Row, Table, TableState},
};

use crate::app::App;
use crate::modes::Mode;
use crate::parser::{Section, SectionKind};

/// Draw a `Table` section into `area`.
///
/// Layout:
/// - First row of the widget: bold column headers
/// - Remaining rows: data cells
/// - Cursor cell: bright blue background
/// - Visual selection: dark-gray background
/// - Scrolling: a `row_offset` is computed so the cursor row is always visible
pub fn draw_table(frame: &mut Frame, area: Rect, app: &App, section: &Section) {
    let (headers, rows) = match &section.kind {
        SectionKind::Table { headers, rows } => (headers, rows),
        _ => return, // wrong kind — should never happen
    };

    if headers.is_empty() {
        return;
    }

    // -----------------------------------------------------------------------
    // Compute the visible row window so the cursor is always on screen.
    // We leave 3 rows for the block border + header.
    // -----------------------------------------------------------------------
    let inner_height = area.height.saturating_sub(3) as usize; // rows available for data
    let inner_height = inner_height.max(1);

    let cursor_row = app.cursor.0;
    let cursor_col = app.cursor.1;

    // The row_offset is stored on App; here we derive the *display* window
    // purely from cursor position so this function stays stateless.
    let row_offset = compute_row_offset(app.row_offset, cursor_row, inner_height);

    // -----------------------------------------------------------------------
    // Build visual-selection set for fast lookup
    // -----------------------------------------------------------------------
    let visual_cells = build_visual_set(app);

    // -----------------------------------------------------------------------
    // Column widths: fixed equal distribution, minimum 6 chars each
    // -----------------------------------------------------------------------
    let n_cols = headers.len().max(1);
    let constraints: Vec<Constraint> = headers
        .iter()
        .map(|h| Constraint::Min(h.len().max(6) as u16))
        .collect();

    // -----------------------------------------------------------------------
    // Header row
    // -----------------------------------------------------------------------
    let header_cells: Vec<Cell> = headers
        .iter()
        .enumerate()
        .map(|(col_idx, h)| {
            let style = if col_idx == cursor_col && app.mode != Mode::Visual {
                // Highlight the active column header with an underline
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
                    .add_modifier(Modifier::UNDERLINED)
            } else {
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            };
            Cell::from(h.as_str()).style(style)
        })
        .collect();

    let header_row = Row::new(header_cells)
        .style(Style::default().bg(Color::DarkGray))
        .height(1);

    // -----------------------------------------------------------------------
    // Data rows (only the visible window)
    // -----------------------------------------------------------------------
    let visible_rows: Vec<Row> = rows
        .iter()
        .enumerate()
        .skip(row_offset)
        .take(inner_height)
        .map(|(row_idx, row_data)| {
            let cells: Vec<Cell> = (0..n_cols)
                .map(|col_idx| {
                    let value = row_data.get(col_idx).map(|s| s.as_str()).unwrap_or("");

                    // Determine cell style
                    let style = cell_style(app, row_idx, col_idx, &visual_cells);

                    // If this is the actively edited cell in Insert mode, show
                    // the insert buffer instead of the stored value.
                    let display = if app.mode == Mode::Insert
                        && row_idx == cursor_row
                        && col_idx == cursor_col
                    {
                        format!("{}_", app.insert_buf)
                    } else {
                        value.to_string()
                    };

                    Cell::from(display).style(style)
                })
                .collect();

            Row::new(cells).height(1)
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
    // Render with a TableState so ratatui knows which row is "selected"
    // (used for scrollbar hints, not for our highlight logic which is
    // cell-level, not row-level).
    // -----------------------------------------------------------------------
    let table_widget = Table::new(visible_rows, constraints.clone())
        .header(header_row)
        .block(block)
        .column_spacing(1);

    let mut state = TableState::default();
    // Highlight the cursor row in the *visible* window
    if !rows.is_empty() {
        let visible_cursor = cursor_row.saturating_sub(row_offset);
        state.select(Some(visible_cursor));
    }

    frame.render_stateful_widget(table_widget, area, &mut state);

    // -----------------------------------------------------------------------
    // Scroll indicator (simple line number in top-right corner)
    // -----------------------------------------------------------------------
    if rows.len() > inner_height {
        let total = rows.len();
        let indicator = format!(" {}/{} ", cursor_row + 1, total);
        let x = area.x + area.width.saturating_sub(indicator.len() as u16 + 1);
        let y = area.y;
        if x < area.x + area.width && y < area.y + area.height {
            let scroll_rect = Rect {
                x,
                y,
                width: indicator.len() as u16,
                height: 1,
            };
            frame.render_widget(
                ratatui::widgets::Paragraph::new(Line::from(vec![Span::styled(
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
pub fn compute_row_offset(current_offset: usize, cursor_row: usize, window: usize) -> usize {
    if cursor_row < current_offset {
        cursor_row
    } else if cursor_row >= current_offset + window {
        cursor_row + 1 - window
    } else {
        current_offset
    }
}

/// Determine the style for a single data cell.
fn cell_style(
    app: &App,
    row_idx: usize,
    col_idx: usize,
    visual_cells: &std::collections::HashSet<(usize, usize)>,
) -> Style {
    let is_cursor = row_idx == app.cursor.0 && col_idx == app.cursor.1;
    let is_visual = visual_cells.contains(&(row_idx, col_idx));

    if is_cursor && app.mode != Mode::Visual {
        // Active cursor cell
        Style::default()
            .bg(Color::Blue)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else if is_cursor && app.mode == Mode::Visual {
        // Cursor inside visual selection — blend: use a brighter highlight
        Style::default()
            .bg(Color::LightBlue)
            .fg(Color::Black)
            .add_modifier(Modifier::BOLD)
    } else if is_visual {
        // Inside visual selection, not the cursor
        Style::default().bg(Color::DarkGray).fg(Color::White)
    } else {
        Style::default()
    }
}

/// Build the set of (row, col) cells that are inside the current visual
/// selection (if any).
fn build_visual_set(app: &App) -> std::collections::HashSet<(usize, usize)> {
    let mut set = std::collections::HashSet::new();
    if app.mode != Mode::Visual {
        return set;
    }
    if let Some((ar, ac)) = app.visual_anchor {
        let (cr, cc) = app.cursor;
        let min_r = ar.min(cr);
        let max_r = ar.max(cr);
        let min_c = ac.min(cc);
        let max_c = ac.max(cc);
        for r in min_r..=max_r {
            for c in min_c..=max_c {
                set.insert((r, c));
            }
        }
    }
    set
}
