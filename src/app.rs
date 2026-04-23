// ---------------------------------------------------------------------------
// app.rs — App struct, event loop, and all key handlers
// ---------------------------------------------------------------------------

use std::io;
use std::path::{Path, PathBuf};

use anyhow::Result;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::CrosstermBackend};

use crate::actions;
use crate::modes::Mode;
use crate::parser::{Section, SectionKind, Sheet};

// ---------------------------------------------------------------------------
// Help text
// ---------------------------------------------------------------------------

const HELP_TEXT: &str = "\
:w save  :w <file> save copy  :q quit  :wq save+quit  :wq <file> save copy+quit  :q! force quit  \
:rc/:revcomp reverse complement selected cell(s)  \
:help show this message";

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    /// The parsed samplesheet data.
    pub sheet: Sheet,

    /// Path to save to on `:w` / `:wq`.
    pub file_path: PathBuf,

    /// Current editor mode.
    pub mode: Mode,

    /// Index into `visible_sections()`.
    pub active_section_idx: usize,

    /// (row, col) cursor within the active section's data rows.
    pub cursor: (usize, usize),

    /// Top row of the visible window (for scrolling).
    pub row_offset: usize,

    /// Anchor of the current visual selection.
    pub visual_anchor: Option<(usize, usize)>,

    /// Clipboard — 2-D grid of strings.
    pub clipboard: Vec<Vec<String>>,

    /// What the user is typing in Command mode.
    pub command_buf: String,

    /// Current cell edit buffer (Insert mode).
    pub insert_buf: String,

    /// Ephemeral message shown in the status bar.
    pub status_msg: String,

    /// Whether there are unsaved changes.
    pub dirty: bool,

    /// Set to true when the event loop should exit.
    quit: bool,
}

impl App {
    // -----------------------------------------------------------------------
    // Constructor
    // -----------------------------------------------------------------------

    pub fn new(sheet: Sheet, file_path: PathBuf) -> Self {
        App {
            sheet,
            file_path,
            mode: Mode::Normal,
            active_section_idx: 0,
            cursor: (0, 0),
            row_offset: 0,
            visual_anchor: None,
            clipboard: Vec::new(),
            command_buf: String::new(),
            insert_buf: String::new(),
            status_msg: String::new(),
            dirty: false,
            quit: false,
        }
    }

    // -----------------------------------------------------------------------
    // Entry point
    // -----------------------------------------------------------------------

    /// Run the TUI event loop.
    pub fn run(sheet: Sheet, file_path: &Path) -> Result<()> {
        // Install a panic hook that restores the terminal before printing.
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            // Best-effort terminal restore
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
            original_hook(panic_info);
        }));

        // Set up terminal
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        let mut app = App::new(sheet, file_path.to_path_buf());

        // Clamp initial cursor to the first visible section
        app.clamp_cursor();

        let result = app.event_loop(&mut terminal);

        // Always restore terminal
        disable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
        terminal.show_cursor()?;

        result
    }

    // -----------------------------------------------------------------------
    // Event loop
    // -----------------------------------------------------------------------

    fn event_loop<B: ratatui::backend::Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        loop {
            // Draw
            terminal.draw(|frame| {
                crate::ui::draw(frame, self);
            })?;

            // Poll for events with a 250 ms timeout
            if event::poll(std::time::Duration::from_millis(250))?
                && let Event::Key(key) = event::read()?
            {
                self.handle_key(key);
            }

            if self.quit {
                break;
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Top-level key dispatcher
    // -----------------------------------------------------------------------

    fn handle_key(&mut self, key: KeyEvent) {
        // Global: Ctrl-C always quits (even if dirty — emergency exit)
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }

        match self.mode {
            Mode::Normal => self.handle_normal(key),
            Mode::Insert => self.handle_insert(key),
            Mode::Visual => self.handle_visual(key),
            Mode::Command => self.handle_command(key),
        }
    }

    // -----------------------------------------------------------------------
    // Normal mode
    // -----------------------------------------------------------------------

    fn handle_normal(&mut self, key: KeyEvent) {
        match key.code {
            // Movement
            KeyCode::Char('h') | KeyCode::Left => self.move_cursor(0, -1),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1, 0),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1, 0),
            KeyCode::Char('l') | KeyCode::Right => self.move_cursor(0, 1),

            // Section navigation
            KeyCode::Tab => self.next_section(),
            KeyCode::BackTab => self.prev_section(),

            // Mode transitions
            KeyCode::Char('v') => {
                self.mode = Mode::Visual;
                self.visual_anchor = Some(self.cursor);
                self.status_msg = String::new();
            }
            KeyCode::Char('i') => {
                // If cursor is on a KeyValue key cell (col 0), snap to value (col 1)
                self.mode = Mode::Insert;
                self.clamp_kv_col();
                let val = self.current_cell_value();
                self.insert_buf = val;
                self.status_msg = String::new();
            }
            KeyCode::Char('c') => {
                // If cursor is on a KeyValue key cell (col 0), snap to value (col 1)
                self.mode = Mode::Insert;
                self.clamp_kv_col();
                // Clear current cell and enter Insert mode
                let section_name = self.active_section_name().to_string();
                let (row, col) = self.cursor;
                actions::clear_cells(&mut self.sheet, &section_name, &[(row, col)]);
                self.dirty = true;
                self.insert_buf = String::new();
                self.status_msg = String::new();
            }
            KeyCode::Char('x') => {
                // Cut: yank then clear
                let section_name = self.active_section_name().to_string();
                let (row, col) = self.cursor;
                self.clipboard = actions::yank_cells(&self.sheet, &section_name, &[(row, col)]);
                actions::clear_cells(&mut self.sheet, &section_name, &[(row, col)]);
                self.dirty = true;
                self.status_msg = "cut 1 cell".to_string();
            }
            KeyCode::Char('y') => {
                // Yank current cell
                let section_name = self.active_section_name().to_string();
                let (row, col) = self.cursor;
                self.clipboard = actions::yank_cells(&self.sheet, &section_name, &[(row, col)]);
                self.status_msg = "yanked 1 cell".to_string();
            }
            KeyCode::Char('p') => {
                // Paste clipboard at cursor
                if !self.clipboard.is_empty() {
                    let section_name = self.active_section_name().to_string();
                    let (row, col) = self.cursor;
                    actions::paste_cells(
                        &mut self.sheet,
                        &section_name,
                        row,
                        col,
                        &self.clipboard.clone(),
                    );
                    self.dirty = true;
                    self.status_msg = "pasted".to_string();
                } else {
                    self.status_msg = "clipboard empty".to_string();
                }
            }
            KeyCode::Char(':') => {
                self.mode = Mode::Command;
                self.command_buf = String::new();
                self.status_msg = String::new();
            }
            KeyCode::Char('q') => {
                if self.dirty {
                    self.status_msg =
                        "Unsaved changes! Use :wq to save and quit, or :q! to force quit."
                            .to_string();
                } else {
                    self.quit = true;
                }
            }

            // G / gg style navigation
            KeyCode::Char('G') => {
                // Jump to last row
                let n = self.active_row_count();
                if n > 0 {
                    self.cursor.0 = n - 1;
                    self.clamp_cursor();
                    self.sync_row_offset();
                }
            }

            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Insert mode
    // -----------------------------------------------------------------------

    fn handle_insert(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                // Commit insert_buf to the current cell(s) and return to Normal
                self.commit_insert();
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                self.commit_insert();
                self.mode = Mode::Normal;
                // Advance cursor down one row if possible
                let n = self.active_row_count();
                if self.cursor.0 + 1 < n {
                    self.cursor.0 += 1;
                    self.sync_row_offset();
                }
            }
            KeyCode::Backspace => {
                self.insert_buf.pop();
            }
            KeyCode::Char(c) => {
                self.insert_buf.push(c);
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Visual mode
    // -----------------------------------------------------------------------

    fn handle_visual(&mut self, key: KeyEvent) {
        match key.code {
            // Movement — selection extends from anchor to cursor
            KeyCode::Char('h') | KeyCode::Left => self.move_cursor(0, -1),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1, 0),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1, 0),
            KeyCode::Char('l') | KeyCode::Right => self.move_cursor(0, 1),

            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.visual_anchor = None;
                self.status_msg = String::new();
            }

            KeyCode::Char('i') => {
                // Enter Insert mode for multi-cell edit
                self.insert_buf = String::new();
                self.mode = Mode::Insert;
            }
            KeyCode::Char('c') => {
                // Clear selected cells and enter Insert mode
                let sel = self.visual_selection();
                let section_name = self.active_section_name().to_string();
                actions::clear_cells(&mut self.sheet, &section_name, &sel);
                self.dirty = true;
                self.visual_anchor = None;
                self.insert_buf = String::new();
                self.mode = Mode::Insert;
                self.status_msg = format!("cleared {} cells", sel.len());
            }
            KeyCode::Char('x') => {
                // Cut selection
                let sel = self.visual_selection();
                let section_name = self.active_section_name().to_string();
                self.clipboard = actions::yank_cells(&self.sheet, &section_name, &sel);
                actions::clear_cells(&mut self.sheet, &section_name, &sel);
                self.dirty = true;
                self.status_msg = format!("cut {} cells", sel.len());
                self.visual_anchor = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Char(':') => {
                // Enter Command mode while keeping the visual selection intact
                // so that commands like :rc can operate on it
                self.mode = Mode::Command;
                self.command_buf = String::new();
                self.status_msg = String::new();
            }
            KeyCode::Char('y') => {
                // Yank selection
                let sel = self.visual_selection();
                let section_name = self.active_section_name().to_string();
                self.clipboard = actions::yank_cells(&self.sheet, &section_name, &sel);
                self.status_msg = format!("yanked {} cells", sel.len());
                self.visual_anchor = None;
                self.mode = Mode::Normal;
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Command mode
    // -----------------------------------------------------------------------

    fn handle_command(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.command_buf = String::new();
            }
            KeyCode::Backspace => {
                if self.command_buf.is_empty() {
                    // If buffer is empty and user hits backspace, cancel command mode
                    self.mode = Mode::Normal;
                } else {
                    self.command_buf.pop();
                }
            }
            KeyCode::Enter => {
                let cmd = self.command_buf.trim().to_string();
                self.command_buf = String::new();
                self.mode = Mode::Normal;
                self.execute_command(&cmd);
            }
            KeyCode::Char(c) => {
                self.command_buf.push(c);
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Command execution
    // -----------------------------------------------------------------------

    fn execute_command(&mut self, cmd: &str) {
        // Split into verb and optional argument so commands like `:w file.csv`
        // and `:wq file.csv` can carry a target path.
        let (verb, arg) = match cmd.splitn(2, ' ').collect::<Vec<_>>().as_slice() {
            [v, a] => (*v, Some(a.trim())),
            [v] => (*v, None),
            _ => return,
        };

        match verb {
            "w" => match arg {
                // :w <filename> — write to a different file, keep editing the original
                Some(path) => match self.save_to(std::path::Path::new(path)) {
                    Ok(()) => self.status_msg = format!("\"{}\" written", path),
                    Err(e) => self.status_msg = format!("Error writing: {}", e),
                },
                // :w — overwrite the file we opened
                None => match self.save() {
                    Ok(()) => self.status_msg = format!("\"{}\" written", self.file_name()),
                    Err(e) => self.status_msg = format!("Error writing: {}", e),
                },
            },
            "q" => {
                if arg.is_some() {
                    self.status_msg =
                        ":q does not take an argument — did you mean :wq <file>?".to_string();
                } else if self.dirty {
                    self.status_msg =
                        "Unsaved changes! Use :wq to save and quit, or :q! to force quit."
                            .to_string();
                } else {
                    self.quit = true;
                }
            }
            "q!" => {
                self.quit = true;
            }
            "wq" | "wq!" => match arg {
                // :wq <filename> — write to a different file, then quit
                Some(path) => match self.save_to(std::path::Path::new(path)) {
                    Ok(()) => {
                        self.status_msg = format!("\"{}\" written", path);
                        self.quit = true;
                    }
                    Err(e) => self.status_msg = format!("Error writing: {}", e),
                },
                // :wq — overwrite the file we opened, then quit
                None => match self.save() {
                    Ok(()) => self.quit = true,
                    Err(e) => self.status_msg = format!("Error writing: {}", e),
                },
            },
            "rc" | "revcomp" => {
                let section_name = self.active_section_name().to_string();
                let selection = self.visual_selection();
                match actions::rev_comp_cells(&mut self.sheet, &section_name, &selection) {
                    Ok(n) => {
                        self.dirty = true;
                        self.visual_anchor = None;
                        self.status_msg = format!(
                            "reverse complemented {} cell{}",
                            n,
                            if n == 1 { "" } else { "s" }
                        );
                    }
                    Err(e) => self.status_msg = format!("revcomp error: {}", e),
                }
            }
            "help" => {
                self.status_msg = HELP_TEXT.to_string();
            }
            _ => {
                self.status_msg = format!("Unknown command: :{} (type :help for commands)", cmd);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Save
    // -----------------------------------------------------------------------

    fn save(&mut self) -> Result<()> {
        self.save_to(&self.file_path.clone())?;
        self.dirty = false;
        Ok(())
    }

    /// Serialise the sheet and write it to `path`.
    ///
    /// Unlike `save`, this does NOT update `self.file_path` or clear the dirty
    /// flag — the user keeps editing the original file. This mirrors vim's
    /// `:w <filename>` behaviour.
    fn save_to(&self, path: &std::path::Path) -> Result<()> {
        use crate::parser::Format;
        use crate::parser::Parser as ParserTrait;

        let content = match self.sheet.format {
            Format::IlluminaV2 => crate::parser::illumina::IlluminaV2Parser::write(&self.sheet)?,
            Format::FlatTable(_) => crate::parser::write_flat_table(&self.sheet)?,
        };

        std::fs::write(path, content)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Cursor movement
    // -----------------------------------------------------------------------

    fn move_cursor(&mut self, dr: i32, dc: i32) {
        let n_rows = self.active_row_count();
        let n_cols = self.active_col_count();

        if n_rows == 0 || n_cols == 0 {
            return;
        }

        let new_row = (self.cursor.0 as i32 + dr).clamp(0, (n_rows as i32) - 1) as usize;
        let new_col = (self.cursor.1 as i32 + dc).clamp(0, (n_cols as i32) - 1) as usize;

        self.cursor = (new_row, new_col);
        self.clamp_kv_col();
        self.sync_row_offset();
    }

    /// In Insert mode, KeyValue sections only allow editing the value column (col 1).
    /// In Normal/Visual mode the cursor is free to visit col 0 (the key) as well.
    fn clamp_kv_col(&mut self) {
        if matches!(self.mode, Mode::Insert) {
            if let Some((_, section)) = self.visible_sections().get(self.active_section_idx)
                && matches!(section.kind, SectionKind::KeyValue { .. })
            {
                self.cursor.1 = 1;
            }
        }
    }

    /// Clamp cursor to valid bounds for the current section.
    pub fn clamp_cursor(&mut self) {
        let n_rows = self.active_row_count();
        let n_cols = self.active_col_count();

        if n_rows == 0 {
            self.cursor.0 = 0;
        } else {
            self.cursor.0 = self.cursor.0.min(n_rows - 1);
        }

        if n_cols == 0 {
            self.cursor.1 = 0;
        } else {
            self.cursor.1 = self.cursor.1.min(n_cols - 1);
        }

        self.clamp_kv_col();
    }

    /// Update `row_offset` so cursor row is visible.
    /// We use a conservative window size here since we don't know the
    /// terminal height; the widget uses the real height.  We track offset
    /// separately so widgets can use it directly.
    fn sync_row_offset(&mut self) {
        // We use a large enough assumed window so the offset lags behind
        // naturally.  The widget will recompute it precisely; we just need
        // row_offset to be a reasonable starting point.
        let assumed_window: usize = 20;
        let row = self.cursor.0;

        if row < self.row_offset {
            self.row_offset = row;
        } else if row >= self.row_offset + assumed_window {
            self.row_offset = row + 1 - assumed_window;
        }
    }

    // -----------------------------------------------------------------------
    // Section navigation
    // -----------------------------------------------------------------------

    fn next_section(&mut self) {
        let n = self.visible_sections().len();
        if n == 0 {
            return;
        }
        self.active_section_idx = (self.active_section_idx + 1) % n;
        self.cursor = (0, 0);
        self.row_offset = 0;
        self.visual_anchor = None;
        self.clamp_cursor();
        self.status_msg = String::new();
    }

    fn prev_section(&mut self) {
        let n = self.visible_sections().len();
        if n == 0 {
            return;
        }
        self.active_section_idx = if self.active_section_idx == 0 {
            n - 1
        } else {
            self.active_section_idx - 1
        };
        self.cursor = (0, 0);
        self.row_offset = 0;
        self.visual_anchor = None;
        self.clamp_cursor();
        self.status_msg = String::new();
    }

    // -----------------------------------------------------------------------
    // Visible sections
    // -----------------------------------------------------------------------

    /// Returns all sections whose name does NOT start with `__`.
    pub fn visible_sections(&self) -> Vec<(&str, &Section)> {
        self.sheet
            .sections
            .iter()
            .filter(|(name, _)| !name.starts_with("__"))
            .map(|(name, section)| (name.as_str(), section))
            .collect()
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    /// Name of the currently active visible section.
    pub fn active_section_name(&self) -> &str {
        self.visible_sections()
            .get(self.active_section_idx)
            .map(|(name, _)| *name)
            .unwrap_or("")
    }

    /// Number of data rows in the active section.
    fn active_row_count(&self) -> usize {
        let name = self.active_section_name();
        if name.is_empty() {
            return 0;
        }
        actions::section_row_count(&self.sheet, name)
    }

    /// Number of columns in the active section.
    fn active_col_count(&self) -> usize {
        let name = self.active_section_name();
        if name.is_empty() {
            return 0;
        }
        actions::section_col_count(&self.sheet, name)
    }

    /// Value of the cell currently under the cursor.
    fn current_cell_value(&self) -> String {
        let name = self.active_section_name();
        if name.is_empty() {
            return String::new();
        }
        actions::get_cell(&self.sheet, name, self.cursor.0, self.cursor.1)
    }

    /// Commit the insert buffer to the current cell (and, in Visual mode,
    /// to all selected cells).
    fn commit_insert(&mut self) {
        let section_name = self.active_section_name().to_string();
        if section_name.is_empty() {
            return;
        }

        let value = self.insert_buf.clone();

        if self.mode == Mode::Insert {
            // Was Visual + i: write to all originally selected cells if we
            // still have an anchor; otherwise just the cursor cell.
            if let Some(anchor) = self.visual_anchor {
                let (cr, cc) = self.cursor;
                let (ar, ac) = anchor;
                let min_r = ar.min(cr);
                let max_r = ar.max(cr);
                let min_c = ac.min(cc);
                let max_c = ac.max(cc);
                for r in min_r..=max_r {
                    for c in min_c..=max_c {
                        actions::set_cell(&mut self.sheet, &section_name, r, c, value.clone());
                    }
                }
                self.visual_anchor = None;
            } else {
                let (row, col) = self.cursor;
                actions::set_cell(&mut self.sheet, &section_name, row, col, value);
            }
            self.dirty = true;
        }
    }

    /// Build a sorted list of (row, col) cells in the current visual selection.
    fn visual_selection(&self) -> Vec<(usize, usize)> {
        if let Some((ar, ac)) = self.visual_anchor {
            let (cr, cc) = self.cursor;
            actions::rect_selection(ar, ac, cr, cc)
        } else {
            vec![self.cursor]
        }
    }

    /// Friendly file name for status messages.
    fn file_name(&self) -> String {
        self.file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string()
    }
}
