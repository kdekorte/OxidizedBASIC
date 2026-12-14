//! The DataGrid control's data: a table of text cells with fixed header
//! rows and columns, a current cell, and an `Editable` switch. Render-
//! agnostic, like the rest of the form model.

use serde::{Deserialize, Serialize};

/// Width in pixels a new column gets.
pub const DEFAULT_COL_WIDTH: f32 = 80.0;
/// Height in pixels a new row gets.
pub const DEFAULT_ROW_HEIGHT: f32 = 22.0;
/// The largest number of cells a grid may allocate, in either the designer or
/// at run time.
pub const MAX_GRID_CELLS: usize = 1_000_000;
/// A separate side limit also bounds row/column metadata for degenerate grids.
pub const MAX_GRID_SIDE: usize = 100_000;

/// Whether `rows` by `cols` fits both grid allocation limits.
pub fn size_is_allowed(rows: usize, cols: usize) -> bool {
    rows <= MAX_GRID_SIDE
        && cols <= MAX_GRID_SIDE
        && rows
            .checked_mul(cols)
            .is_some_and(|cells| cells <= MAX_GRID_CELLS)
}

/// A DataGrid's contents and settings. `Default` is a new grid as dropped
/// from the toolbox: 5 x 5 cells with one fixed header row and column.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GridSpec {
    /// `Rows` and `Cols`, fixed ones included.
    pub rows: usize,
    pub cols: usize,
    /// `FixedRows` and `FixedCols`: the header cells, which are never edited.
    pub fixed_rows: usize,
    pub fixed_cols: usize,
    /// `Editable`: whether the user can change a cell. The program can
    /// always set `TextMatrix`.
    pub editable: bool,
    /// The current cell (`Row`, `Col`).
    pub row: usize,
    pub col: usize,
    /// `rows` lists of `cols` texts.
    pub cells: Vec<Vec<String>>,
    /// `ColWidth(c)` and `RowHeight(r)`, in pixels.
    pub col_widths: Vec<f32>,
    pub row_heights: Vec<f32>,
    /// `TopRow` and `LeftCol`: the first scrolling row and column in view
    /// (the fixed ones always show).
    pub top_row: usize,
    pub left_col: usize,
    /// `ScrollBars`: 0 none, 1 horizontal, 2 vertical, 3 both.
    pub scroll_bars: u8,
    /// The text the user has typed into the current cell while it is being
    /// edited, as `ValidateEdit` reads it as `Text`; `None` when not editing.
    #[serde(skip)]
    pub pending_text: Option<String>,
}

impl Default for GridSpec {
    fn default() -> GridSpec {
        GridSpec::new(5, 5)
    }
}

impl GridSpec {
    /// An empty grid of `rows` x `cols` with one fixed row and column (fewer
    /// when the grid is smaller), the current cell the first editable one.
    /// Oversized dimensions produce an empty grid; use `resize`'s return value
    /// when the caller needs to report a rejected size.
    pub fn new(rows: usize, cols: usize) -> GridSpec {
        let mut g = GridSpec {
            rows: 0,
            cols: 0,
            fixed_rows: 1,
            fixed_cols: 1,
            editable: false,
            row: 0,
            col: 0,
            cells: Vec::new(),
            col_widths: Vec::new(),
            row_heights: Vec::new(),
            top_row: 0,
            left_col: 0,
            scroll_bars: 3,
            pending_text: None,
        };
        if !g.resize(rows, cols) {
            // Keep an invalid or legacy oversized form from allocating during
            // deserialization or direct model construction.
            g.resize(0, 0);
        }
        g.row = g.fixed_rows.min(g.rows.saturating_sub(1));
        g.col = g.fixed_cols.min(g.cols.saturating_sub(1));
        g
    }

    /// Set the size, keeping the cells (and widths and heights) that still
    /// fit. The fixed counts and the current cell are pulled back inside.
    pub fn resize(&mut self, rows: usize, cols: usize) -> bool {
        if !size_is_allowed(rows, cols) {
            return false;
        }
        self.cells.resize_with(rows, Vec::new);
        for r in &mut self.cells {
            r.resize(cols, String::new());
        }
        self.col_widths.resize(cols, DEFAULT_COL_WIDTH);
        self.row_heights.resize(rows, DEFAULT_ROW_HEIGHT);
        self.rows = rows;
        self.cols = cols;
        self.fixed_rows = self.fixed_rows.min(rows);
        self.fixed_cols = self.fixed_cols.min(cols);
        self.row = self.row.min(rows.saturating_sub(1));
        self.col = self.col.min(cols.saturating_sub(1));
        self.clamp_view();
        true
    }

    /// Pull `TopRow` and `LeftCol` back to a scrolling row and column.
    pub fn clamp_view(&mut self) {
        let last_row = self.rows.saturating_sub(1).max(self.fixed_rows);
        let last_col = self.cols.saturating_sub(1).max(self.fixed_cols);
        self.top_row = self.top_row.max(self.fixed_rows).min(last_row);
        self.left_col = self.left_col.max(self.fixed_cols).min(last_col);
    }

    /// Whether `(r, c)` is a cell of the grid.
    pub fn contains(&self, r: usize, c: usize) -> bool {
        r < self.rows && c < self.cols
    }

    /// Whether `(r, c)` is a header cell (in a fixed row or column).
    pub fn is_fixed(&self, r: usize, c: usize) -> bool {
        r < self.fixed_rows || c < self.fixed_cols
    }

    /// Whether the user may edit `(r, c)`: the grid is editable and the cell
    /// is not a header.
    pub fn can_edit(&self, r: usize, c: usize) -> bool {
        self.editable && self.contains(r, c) && !self.is_fixed(r, c)
    }

    /// The text of a cell, or `None` outside the grid.
    pub fn cell(&self, r: usize, c: usize) -> Option<&str> {
        self.cells.get(r)?.get(c).map(String::as_str)
    }

    /// Set a cell's text. `false` (and no change) outside the grid.
    pub fn set_cell(&mut self, r: usize, c: usize, text: &str) -> bool {
        match self.cells.get_mut(r).and_then(|row| row.get_mut(c)) {
            Some(cell) => {
                *cell = text.to_string();
                true
            }
            None => false,
        }
    }

    /// Make `(r, c)` the current cell. `false` (and no change) outside.
    pub fn select(&mut self, r: usize, c: usize) -> bool {
        if !self.contains(r, c) {
            return false;
        }
        self.row = r;
        self.col = c;
        true
    }

    /// `AddItem`: append a row whose cells are the tab-separated parts of
    /// `item` (missing ones empty, extra ones dropped).
    pub fn add_item(&mut self, item: &str) -> bool {
        let Some(rows) = self.rows.checked_add(1) else {
            return false;
        };
        let cols = self.cols;
        if !self.resize(rows, cols) {
            return false;
        }
        for (c, part) in item.split('\t').take(cols).enumerate() {
            self.cells[rows - 1][c] = part.to_string();
        }
        true
    }

    /// `RemoveItem`: delete row `r` (a fixed row can't be removed). `false`
    /// when there is no such row.
    pub fn remove_item(&mut self, r: usize) -> bool {
        if r >= self.rows || r < self.fixed_rows {
            return false;
        }
        self.cells.remove(r);
        self.row_heights.remove(r);
        self.rows -= 1;
        self.row = self.row.min(self.rows.saturating_sub(1));
        self.clamp_view();
        true
    }

    /// `Clear`: empty every cell, keeping the size and settings.
    pub fn clear(&mut self) {
        for row in &mut self.cells {
            for cell in row {
                cell.clear();
            }
        }
    }

    /// `FixedRows`: no more than `Rows`.
    pub fn set_fixed_rows(&mut self, n: usize) -> bool {
        if n > self.rows {
            return false;
        }
        self.fixed_rows = n;
        self.clamp_view();
        true
    }

    /// `FixedCols`: no more than `Cols`.
    pub fn set_fixed_cols(&mut self, n: usize) -> bool {
        if n > self.cols {
            return false;
        }
        self.fixed_cols = n;
        self.clamp_view();
        true
    }

    /// `ColWidth(c)`, `None` outside the grid.
    pub fn col_width(&self, c: usize) -> Option<f32> {
        self.col_widths.get(c).copied()
    }

    /// `RowHeight(r)`, `None` outside the grid.
    pub fn row_height(&self, r: usize) -> Option<f32> {
        self.row_heights.get(r).copied()
    }

    /// Set `ColWidth(c)` (at least 0). `false` outside the grid.
    pub fn set_col_width(&mut self, c: usize, w: f32) -> bool {
        match self.col_widths.get_mut(c) {
            Some(x) => {
                *x = w.max(0.0);
                true
            }
            None => false,
        }
    }

    /// Set `RowHeight(r)` (at least 0). `false` outside the grid.
    pub fn set_row_height(&mut self, r: usize, h: f32) -> bool {
        match self.row_heights.get_mut(r) {
            Some(x) => {
                *x = h.max(0.0);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod allocation_tests {
    use super::*;

    #[test]
    fn size_limit_checks_product_without_overflow() {
        assert!(size_is_allowed(1_000, 1_000));
        assert!(!size_is_allowed(1_001, 1_000));
        assert!(!size_is_allowed(usize::MAX, 2));
        assert!(!size_is_allowed(MAX_GRID_SIDE + 1, 0));
    }

    #[test]
    fn resize_refuses_oversized_grid_without_changing_it() {
        let mut grid = GridSpec::new(2, 3);
        grid.set_cell(1, 2, "kept");
        assert!(!grid.resize(1_001, 1_000));
        assert_eq!((grid.rows, grid.cols), (2, 3));
        assert_eq!(grid.cell(1, 2), Some("kept"));
    }

    #[test]
    fn new_oversized_grid_is_empty_instead_of_allocating() {
        let grid = GridSpec::new(1_001, 1_000);
        assert_eq!((grid.rows, grid.cols), (0, 0));
        assert!(grid.cells.is_empty());
    }

    #[test]
    fn deserialization_rejects_oversized_dimensions() {
        let json = format!(r#"{{"rows":1001,"cols":1000}}"#);
        let error = serde_json::from_str::<GridSpec>(&json).unwrap_err();
        assert!(error.to_string().contains("allocation limit"));
    }
}

impl<'de> Deserialize<'de> for GridSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct StoredGrid {
            rows: usize,
            cols: usize,
            fixed_rows: usize,
            fixed_cols: usize,
            editable: bool,
            row: usize,
            col: usize,
            cells: Vec<Vec<String>>,
            col_widths: Vec<f32>,
            row_heights: Vec<f32>,
            top_row: usize,
            left_col: usize,
            scroll_bars: u8,
        }

        impl Default for StoredGrid {
            fn default() -> Self {
                let grid = GridSpec::default();
                Self {
                    rows: grid.rows,
                    cols: grid.cols,
                    fixed_rows: grid.fixed_rows,
                    fixed_cols: grid.fixed_cols,
                    editable: grid.editable,
                    row: grid.row,
                    col: grid.col,
                    cells: grid.cells,
                    col_widths: grid.col_widths,
                    row_heights: grid.row_heights,
                    top_row: grid.top_row,
                    left_col: grid.left_col,
                    scroll_bars: grid.scroll_bars,
                }
            }
        }

        let stored = StoredGrid::deserialize(deserializer)?;
        if !size_is_allowed(stored.rows, stored.cols)
            || stored.cells.len() > stored.rows
            || stored.cells.iter().any(|row| row.len() > stored.cols)
            || stored.col_widths.len() > stored.cols
            || stored.row_heights.len() > stored.rows
        {
            return Err(serde::de::Error::custom(
                "DataGrid size exceeds the allocation limit",
            ));
        }

        // Rebuild the model only after validating all allocation-bearing data.
        let mut grid = GridSpec::new(stored.rows, stored.cols);
        for (r, row) in stored.cells.into_iter().take(grid.rows).enumerate() {
            for (c, cell) in row.into_iter().take(grid.cols).enumerate() {
                grid.cells[r][c] = cell;
            }
        }
        for (width, value) in grid.col_widths.iter_mut().zip(stored.col_widths) {
            *width = value;
        }
        for (height, value) in grid.row_heights.iter_mut().zip(stored.row_heights) {
            *height = value;
        }
        grid.fixed_rows = stored.fixed_rows.min(grid.rows);
        grid.fixed_cols = stored.fixed_cols.min(grid.cols);
        grid.row = stored.row.min(grid.rows.saturating_sub(1));
        grid.col = stored.col.min(grid.cols.saturating_sub(1));
        grid.editable = stored.editable;
        grid.top_row = stored.top_row;
        grid.left_col = stored.left_col;
        grid.scroll_bars = stored.scroll_bars;
        grid.clamp_view();
        Ok(grid)
    }
}
