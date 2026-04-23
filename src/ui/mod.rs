// ---------------------------------------------------------------------------
// ui/mod.rs — top-level frame rendering dispatcher
// ---------------------------------------------------------------------------

pub mod kvtable;
pub mod statusbar;
pub mod table;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
};

use crate::app::App;
use crate::parser::SectionKind;

/// Main draw entry point called on every tick.
///
/// Layout (top to bottom):
/// ```
/// ┌─────────────────────────────────┐
/// │  main area  (all but last 2 rows)│
/// ├─────────────────────────────────┤
/// │  status bar (2 rows)             │
/// └─────────────────────────────────┘
/// ```
pub fn draw(frame: &mut Frame, app: &App) {
    let size = frame.area();

    // Split into main content area + 2-row status bar
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(2)])
        .split(size);

    let main_area = chunks[0];
    let status_area = chunks[1];

    // ------------------------------------------------------------------
    // Render the active section
    // ------------------------------------------------------------------
    let visible = app.visible_sections();

    if let Some((_, section)) = visible.get(app.active_section_idx) {
        match &section.kind {
            SectionKind::Table { .. } => {
                table::draw_table(frame, main_area, app, section);
            }
            SectionKind::KeyValue { .. } => {
                kvtable::draw_kvtable(frame, main_area, app, section);
            }
        }
    }

    // ------------------------------------------------------------------
    // Render the status bar
    // ------------------------------------------------------------------
    statusbar::draw_statusbar(frame, status_area, app);
}
