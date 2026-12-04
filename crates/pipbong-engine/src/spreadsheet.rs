//! Price-sheet values, formulas, and saved cell chrome.
//! The spreadsheet widget and the price feed stay in the Windows program.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use serde_json::{json, Value};

use crate::reliability::{
    cell_reference, evaluate_formula, shift_formula_references_at_or_after,
    shift_formula_references_for_column_delete, shift_formula_references_for_row_delete,
    shift_formula_references_in_region, FormulaError,
};

const DEFAULT_ROWS: i32 = 20;
const DEFAULT_COLUMNS: i32 = 8;
const DEFAULT_BASE: &str = "currency:exalted";
const MAX_UNDO: usize = 100;

const BORDER_TOP: u8 = 1;
const BORDER_RIGHT: u8 = 2;
const BORDER_BOTTOM: u8 = 4;
const BORDER_LEFT: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    Empty,
    Number,
    Text,
    Rate,
    Formula,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BorderPreset {
    None,
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CellView {
    pub kind: CellKind,
    pub display: String,
    pub edit: String,
    pub error: FormulaError,
}

#[derive(Clone, Debug)]
struct Input {
    kind: CellKind,
    raw: String,
    rate_id: String,
    rate_name: String,
}

#[derive(Clone, Debug)]
struct Quote {
    name: String,
    primary: f64,
}

#[derive(Clone, Debug)]
pub struct PriceSheet {
    rows: i32,
    columns: i32,
    cells: BTreeMap<(i32, i32), Input>,
    borders: BTreeMap<(i32, i32), u8>,
    background: BTreeMap<(i32, i32), String>,
    foreground: BTreeMap<(i32, i32), String>,
    bases: BTreeMap<(i32, i32), String>,
    base_id: String,
    decimals: i32,
    rates_valid: bool,
    rates: BTreeMap<String, Quote>,
    undo: Vec<SheetSnapshot>,
    redo: Vec<SheetSnapshot>,
}

#[derive(Clone, Debug)]
struct SheetSnapshot {
    rows: i32,
    columns: i32,
    sheet: Value,
}

impl Default for PriceSheet {
    fn default() -> Self {
        Self::new()
    }
}

struct Moved {
    input: Option<Input>,
    border: u8,
    background: Option<String>,
    foreground: Option<String>,
    base: Option<String>,
}

fn valid_span(min: i32, max: i32, count: i32) -> bool {
    min >= 0 && max >= min && max < count
}

fn keep_formula(raw: &str, shift: impl Fn(&str) -> String) -> String {
    let (prefix, body) = raw
        .strip_prefix('=')
        .map(|body| ("=", body))
        .unwrap_or(("", raw));
    let shifted = shift(body);
    if shifted.is_empty() {
        raw.to_string()
    } else {
        format!("{prefix}{shifted}")
    }
}

fn shift_row_insert<T: Clone>(map: &BTreeMap<(i32, i32), T>, at: i32) -> BTreeMap<(i32, i32), T> {
    map.iter()
        .map(|(&(row, col), value)| {
            let row = if row >= at { row + 1 } else { row };
            ((row, col), value.clone())
        })
        .collect()
}

fn shift_column_insert<T: Clone>(
    map: &BTreeMap<(i32, i32), T>,
    at: i32,
) -> BTreeMap<(i32, i32), T> {
    map.iter()
        .map(|(&(row, col), value)| {
            let col = if col >= at { col + 1 } else { col };
            ((row, col), value.clone())
        })
        .collect()
}

fn shift_row_delete<T: Clone>(
    map: &BTreeMap<(i32, i32), T>,
    min: i32,
    max: i32,
    count: i32,
) -> BTreeMap<(i32, i32), T> {
    map.iter()
        .filter_map(|(&(row, col), value)| {
            if row >= min && row <= max {
                return None;
            }
            let row = if row > max { row - count } else { row };
            Some(((row, col), value.clone()))
        })
        .collect()
}

fn shift_column_delete<T: Clone>(
    map: &BTreeMap<(i32, i32), T>,
    min: i32,
    max: i32,
    count: i32,
) -> BTreeMap<(i32, i32), T> {
    map.iter()
        .filter_map(|(&(row, col), value)| {
            if col >= min && col <= max {
                return None;
            }
            let col = if col > max { col - count } else { col };
            Some(((row, col), value.clone()))
        })
        .collect()
}

fn clear_rect<T>(
    map: &mut BTreeMap<(i32, i32), T>,
    min_row: i32,
    min_col: i32,
    max_row: i32,
    max_col: i32,
) {
    map.retain(|&(row, col), _| row < min_row || row > max_row || col < min_col || col > max_col);
}

impl PriceSheet {
    pub fn new() -> Self {
        Self {
            rows: DEFAULT_ROWS,
            columns: DEFAULT_COLUMNS,
            cells: BTreeMap::new(),
            borders: BTreeMap::new(),
            background: BTreeMap::new(),
            foreground: BTreeMap::new(),
            bases: BTreeMap::new(),
            base_id: DEFAULT_BASE.to_string(),
            decimals: 4,
            rates_valid: false,
            rates: BTreeMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn rows(&self) -> i32 {
        self.rows
    }

    pub fn columns(&self) -> i32 {
        self.columns
    }

    pub fn base_id(&self) -> &str {
        &self.base_id
    }

    pub fn decimals(&self) -> i32 {
        self.decimals
    }

    pub fn set_decimals(&mut self, places: i32) {
        let clamped = places.clamp(0, 8);
        if self.decimals != clamped {
            self.decimals = clamped;
        }
    }

    pub fn edit(&mut self, row: i32, col: i32, text: &str) -> bool {
        if !self.contains(row, col) {
            return false;
        }
        let text = text.trim();
        if text.is_empty() {
            self.cells.insert((row, col), blank_input());
            return true;
        }
        if text.starts_with('=') {
            self.cells.insert(
                (row, col),
                Input {
                    kind: CellKind::Formula,
                    raw: text.to_string(),
                    ..blank_input()
                },
            );
            return true;
        }
        if parse_number(text).is_some() {
            self.cells.insert(
                (row, col),
                Input {
                    kind: CellKind::Number,
                    raw: text.to_string(),
                    ..blank_input()
                },
            );
            return true;
        }
        self.cells.insert(
            (row, col),
            Input {
                kind: CellKind::Text,
                raw: text.to_string(),
                ..blank_input()
            },
        );
        true
    }

    pub fn bind_rate(&mut self, row: i32, col: i32, rate_id: &str, rate_name: &str) -> bool {
        let rate_id = normalize_rate_id(rate_id);
        if rate_id.is_empty() || rate_name.is_empty() || row < 0 || col < 0 {
            return false;
        }
        self.ensure(row, col);
        self.cells.insert(
            (row, col),
            Input {
                kind: CellKind::Rate,
                raw: String::new(),
                rate_id,
                rate_name: rate_name.to_string(),
            },
        );
        true
    }

    pub fn set_base_id(&mut self, rate_id: &str) {
        let rate_id = normalize_rate_id(rate_id);
        if rate_id.is_empty() || rate_id == self.base_id {
            return;
        }
        self.base_id = rate_id;
    }

    pub fn set_cell_base(&mut self, row: i32, col: i32, rate_id: &str) -> bool {
        let rate_id = normalize_rate_id(rate_id);
        if rate_id.is_empty() || row < 0 || col < 0 {
            return false;
        }
        self.ensure(row, col);
        self.bases.insert((row, col), rate_id);
        true
    }

    pub fn clear_cell_base(&mut self, row: i32, col: i32) {
        self.bases.remove(&(row, col));
    }

    pub fn set_rates(&mut self, valid: bool, rates: Vec<(String, String, f64)>) {
        self.rates_valid = valid;
        self.rates.clear();
        for (id, name, primary) in rates {
            self.rates.insert(id, Quote { name, primary });
        }
        if !valid {
            return;
        }
        if !self.rates.contains_key(&self.base_id) {
            let legacy = rate_item_id(&self.base_id).to_string();
            let composite = format!("currency:{legacy}");
            let divine = "currency:divine".to_string();
            let fallback = self.rates.keys().next().cloned();
            if self.rates.contains_key(&composite) {
                self.base_id = composite;
            } else if self.rates.contains_key(&divine) {
                self.base_id = divine;
            } else if let Some(id) = fallback {
                self.base_id = id;
            }
        }
        for cell in self.cells.values_mut() {
            if cell.kind != CellKind::Rate || cell.rate_id.is_empty() {
                continue;
            }
            if let Some(quote) = self.rates.get(&cell.rate_id) {
                if !quote.name.is_empty() {
                    cell.rate_name = quote.name.clone();
                }
            }
        }
    }

    pub fn apply_border(
        &mut self,
        min_row: i32,
        min_col: i32,
        max_row: i32,
        max_col: i32,
        preset: BorderPreset,
    ) -> bool {
        if min_row < 0 || min_col < 0 || max_row < min_row || max_col < min_col {
            return false;
        }
        if preset == BorderPreset::Inside && min_row == max_row && min_col == max_col {
            return false;
        }
        for row in min_row..=max_row {
            for col in min_col..=max_col {
                self.ensure(row, col);
                let mut mask = self.borders.get(&(row, col)).copied().unwrap_or(0);
                match preset {
                    BorderPreset::None => mask = 0,
                    BorderPreset::All => {
                        mask = BORDER_TOP | BORDER_RIGHT | BORDER_BOTTOM | BORDER_LEFT;
                    }
                    BorderPreset::Outside => {
                        if row == min_row {
                            mask |= BORDER_TOP;
                        }
                        if row == max_row {
                            mask |= BORDER_BOTTOM;
                        }
                        if col == min_col {
                            mask |= BORDER_LEFT;
                        }
                        if col == max_col {
                            mask |= BORDER_RIGHT;
                        }
                    }
                    BorderPreset::Inside => {
                        if row > min_row {
                            mask |= BORDER_TOP;
                        }
                        if row < max_row {
                            mask |= BORDER_BOTTOM;
                        }
                        if col > min_col {
                            mask |= BORDER_LEFT;
                        }
                        if col < max_col {
                            mask |= BORDER_RIGHT;
                        }
                    }
                    BorderPreset::Top => {
                        if row == min_row {
                            mask |= BORDER_TOP;
                        }
                    }
                    BorderPreset::Bottom => {
                        if row == max_row {
                            mask |= BORDER_BOTTOM;
                        }
                    }
                    BorderPreset::Left => {
                        if col == min_col {
                            mask |= BORDER_LEFT;
                        }
                    }
                    BorderPreset::Right => {
                        if col == max_col {
                            mask |= BORDER_RIGHT;
                        }
                    }
                }
                self.store_border(row, col, mask);
            }
        }
        true
    }

    pub fn border(&self, row: i32, col: i32) -> u8 {
        self.borders.get(&(row, col)).copied().unwrap_or(0)
    }

    pub fn set_color(
        &mut self,
        row: i32,
        col: i32,
        background: Option<&str>,
        foreground: Option<&str>,
    ) {
        if row < 0 || col < 0 {
            return;
        }
        if let Some(color) = background.and_then(parse_color) {
            self.ensure(row, col);
            self.background.insert((row, col), color);
        }
        if let Some(color) = foreground.and_then(parse_color) {
            self.ensure(row, col);
            self.foreground.insert((row, col), color);
        }
    }

    pub fn view(&self, row: i32, col: i32) -> CellView {
        let copied = self.cells.get(&(row, col)).map(|cell| {
            (
                cell.kind,
                cell.raw.clone(),
                cell.rate_id.clone(),
                cell.rate_name.clone(),
            )
        });
        let kind = copied
            .as_ref()
            .map(|cell| cell.0)
            .unwrap_or(CellKind::Empty);
        let raw = copied
            .as_ref()
            .map(|cell| cell.1.clone())
            .unwrap_or_default();
        let rate_id = copied
            .as_ref()
            .map(|cell| cell.2.clone())
            .unwrap_or_default();
        let rate_name = copied
            .as_ref()
            .map(|cell| cell.3.clone())
            .unwrap_or_default();
        let mut error = FormulaError::None;
        let display = match kind {
            CellKind::Empty => String::new(),
            CellKind::Number => match parse_number(&raw) {
                Some(value) => self.format_number(value),
                None => {
                    error = FormulaError::Parse;
                    "#ERR".to_string()
                }
            },
            CellKind::Text => raw.clone(),
            CellKind::Rate => {
                match self.rate_in_base(&rate_id, Some(&self.effective_base(row, col))) {
                    Some(value) => self.format_number(value),
                    None => {
                        error = FormulaError::Ref;
                        rate_name.clone()
                    }
                }
            }
            CellKind::Formula => {
                let visiting = RefCell::new(HashSet::new());
                let target = self.effective_base(row, col);
                let result = evaluate_formula(&raw, &|ref_row, ref_col| {
                    self.resolve_value(ref_row, ref_col, &visiting, &target)
                });
                if result.ok {
                    self.format_number(result.value)
                } else {
                    error = result.error;
                    match result.error {
                        FormulaError::Ref => "#REF!".to_string(),
                        FormulaError::DivZero => "#DIV/0!".to_string(),
                        _ => "#ERR".to_string(),
                    }
                }
            }
        };
        let edit = match kind {
            CellKind::Formula if raw.starts_with('=') => raw,
            CellKind::Formula => format!("={raw}"),
            CellKind::Rate => rate_name,
            _ => raw,
        };
        CellView {
            kind,
            display,
            edit,
            error,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut cells = Vec::new();
        for ((row, col), cell) in &self.cells {
            if cell.kind == CellKind::Empty {
                continue;
            }
            let mut entry = json!({
                "col": col,
                "row": row,
                "kind": kind_name(cell.kind),
                "raw": cell.raw,
            });
            if cell.kind == CellKind::Rate {
                entry["currencyId"] = json!(cell.rate_id);
                entry["currencyName"] = json!(cell.rate_name);
            }
            cells.push(entry);
        }
        if self.borders.is_empty()
            && self.background.is_empty()
            && self.foreground.is_empty()
            && self.bases.is_empty()
        {
            return Value::Array(cells);
        }
        let mut version = 2;
        let mut document = json!({
            "version": version,
            "cells": cells,
        });
        if !self.borders.is_empty() {
            let borders: Vec<Value> = self
                .borders
                .iter()
                .filter(|(_, mask)| **mask != 0)
                .map(|((row, col), mask)| json!({"row": row, "col": col, "mask": mask}))
                .collect();
            if !borders.is_empty() {
                document["borders"] = Value::Array(borders);
            }
        }
        let mut colors = BTreeMap::new();
        for (key, color) in &self.background {
            colors.entry(*key).or_insert_with(|| (None, None)).0 = Some(color.clone());
        }
        for (key, color) in &self.foreground {
            colors.entry(*key).or_insert_with(|| (None, None)).1 = Some(color.clone());
        }
        if !colors.is_empty() {
            version = 3;
            let entries: Vec<Value> = colors
                .into_iter()
                .map(|((row, col), (background, foreground))| {
                    let mut entry = json!({"row": row, "col": col});
                    if let Some(color) = background {
                        entry["bg"] = json!(color);
                    }
                    if let Some(color) = foreground {
                        entry["fg"] = json!(color);
                    }
                    entry
                })
                .collect();
            document["colors"] = Value::Array(entries);
        }
        if !self.bases.is_empty() {
            version = 4;
            let entries: Vec<Value> = self
                .bases
                .iter()
                .filter(|(_, id)| !id.is_empty())
                .map(|((row, col), id)| json!({"row": row, "col": col, "currencyId": id}))
                .collect();
            if !entries.is_empty() {
                document["cellBaseCurrencies"] = Value::Array(entries);
            }
        }
        document["version"] = json!(version);
        document
    }

    pub fn from_json(&mut self, document: &Value) {
        self.cells.clear();
        self.borders.clear();
        self.background.clear();
        self.foreground.clear();
        self.bases.clear();
        if let Some(cells) = document.as_array() {
            self.load_cells(cells);
        } else if document.is_object() {
            if let Some(cells) = document.get("cells").and_then(Value::as_array) {
                self.load_cells(cells);
            }
            if let Some(borders) = document.get("borders").and_then(Value::as_array) {
                self.load_borders(borders);
            }
            if let Some(colors) = document.get("colors").and_then(Value::as_array) {
                self.load_colors(colors);
            }
            if let Some(bases) = document.get("cellBaseCurrencies").and_then(Value::as_array) {
                self.load_bases(bases);
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn push_undo(&mut self) {
        self.undo.push(self.capture());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        let Some(snapshot) = self.undo.pop() else {
            return;
        };
        self.redo.push(self.capture());
        if self.redo.len() > MAX_UNDO {
            self.redo.remove(0);
        }
        self.restore(snapshot);
    }

    pub fn redo(&mut self) {
        let Some(snapshot) = self.redo.pop() else {
            return;
        };
        self.undo.push(self.capture());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.restore(snapshot);
    }

    pub fn insert_row(&mut self, mut at: i32) -> bool {
        if at < 0 {
            return false;
        }
        if at > self.rows {
            at = self.rows;
        }
        self.rows += 1;
        self.rewrite_formulas(|body| shift_formula_references_at_or_after(body, at, -1, 1, 0));
        self.cells = shift_row_insert(&self.cells, at);
        self.borders = shift_row_insert(&self.borders, at);
        self.background = shift_row_insert(&self.background, at);
        self.foreground = shift_row_insert(&self.foreground, at);
        self.bases = shift_row_insert(&self.bases, at);
        true
    }

    pub fn insert_column(&mut self, mut at: i32) -> bool {
        if at < 0 {
            return false;
        }
        if at > self.columns {
            at = self.columns;
        }
        self.columns += 1;
        self.rewrite_formulas(|body| shift_formula_references_at_or_after(body, -1, at, 0, 1));
        self.cells = shift_column_insert(&self.cells, at);
        self.borders = shift_column_insert(&self.borders, at);
        self.background = shift_column_insert(&self.background, at);
        self.foreground = shift_column_insert(&self.foreground, at);
        self.bases = shift_column_insert(&self.bases, at);
        true
    }

    pub fn delete_rows(&mut self, min_row: i32, max_row: i32) -> bool {
        if !valid_span(min_row, max_row, self.rows) {
            return false;
        }
        let count = max_row - min_row + 1;
        if self.rows <= count {
            return false;
        }
        self.rewrite_formulas(|body| {
            shift_formula_references_for_row_delete(body, min_row, max_row)
        });
        self.rows -= count;
        self.cells = shift_row_delete(&self.cells, min_row, max_row, count);
        self.borders = shift_row_delete(&self.borders, min_row, max_row, count);
        self.background = shift_row_delete(&self.background, min_row, max_row, count);
        self.foreground = shift_row_delete(&self.foreground, min_row, max_row, count);
        self.bases = shift_row_delete(&self.bases, min_row, max_row, count);
        true
    }

    pub fn delete_columns(&mut self, min_col: i32, max_col: i32) -> bool {
        if !valid_span(min_col, max_col, self.columns) {
            return false;
        }
        let count = max_col - min_col + 1;
        if self.columns <= count {
            return false;
        }
        self.rewrite_formulas(|body| {
            shift_formula_references_for_column_delete(body, min_col, max_col)
        });
        self.columns -= count;
        self.cells = shift_column_delete(&self.cells, min_col, max_col, count);
        self.borders = shift_column_delete(&self.borders, min_col, max_col, count);
        self.background = shift_column_delete(&self.background, min_col, max_col, count);
        self.foreground = shift_column_delete(&self.foreground, min_col, max_col, count);
        self.bases = shift_column_delete(&self.bases, min_col, max_col, count);
        true
    }

    pub fn move_cells(
        &mut self,
        src_min_row: i32,
        src_min_col: i32,
        src_max_row: i32,
        src_max_col: i32,
        dst_min_row: i32,
        dst_min_col: i32,
    ) -> bool {
        if !valid_span(src_min_row, src_max_row, self.rows)
            || !valid_span(src_min_col, src_max_col, self.columns)
            || dst_min_row < 0
            || dst_min_col < 0
        {
            return false;
        }
        let Some(block_rows) = src_max_row
            .checked_sub(src_min_row)
            .and_then(|span| span.checked_add(1))
        else {
            return false;
        };
        let Some(block_cols) = src_max_col
            .checked_sub(src_min_col)
            .and_then(|span| span.checked_add(1))
        else {
            return false;
        };
        let Some(dst_max_row) = dst_min_row.checked_add(block_rows - 1) else {
            return false;
        };
        let Some(dst_max_col) = dst_min_col.checked_add(block_cols - 1) else {
            return false;
        };
        let delta_row = dst_min_row - src_min_row;
        let delta_col = dst_min_col - src_min_col;
        if delta_row == 0 && delta_col == 0 {
            return false;
        }
        self.rows = self.rows.max(dst_max_row + 1);
        self.columns = self.columns.max(dst_max_col + 1);
        let mut cells = self.cells.clone();
        for cell in cells.values_mut() {
            if cell.kind == CellKind::Formula {
                cell.raw = keep_formula(&cell.raw, |body| {
                    shift_formula_references_in_region(
                        body,
                        src_min_row,
                        src_min_col,
                        src_max_row,
                        src_max_col,
                        delta_row,
                        delta_col,
                    )
                });
            }
        }
        let mut moved = BTreeMap::new();
        for row in src_min_row..=src_max_row {
            for col in src_min_col..=src_max_col {
                let dst_row = row + delta_row;
                let dst_col = col + delta_col;
                moved.insert(
                    (dst_row, dst_col),
                    Moved {
                        input: cells
                            .get(&(row, col))
                            .cloned()
                            .filter(|cell| cell.kind != CellKind::Empty),
                        border: self.borders.get(&(row, col)).copied().unwrap_or(0),
                        background: self.background.get(&(row, col)).cloned(),
                        foreground: self.foreground.get(&(row, col)).cloned(),
                        base: self
                            .bases
                            .get(&(row, col))
                            .cloned()
                            .filter(|id| !id.is_empty()),
                    },
                );
            }
        }
        clear_rect(
            &mut cells,
            src_min_row,
            src_min_col,
            src_max_row,
            src_max_col,
        );
        clear_rect(
            &mut cells,
            dst_min_row,
            dst_min_col,
            dst_max_row,
            dst_max_col,
        );
        clear_rect(
            &mut self.borders,
            src_min_row,
            src_min_col,
            src_max_row,
            src_max_col,
        );
        clear_rect(
            &mut self.borders,
            dst_min_row,
            dst_min_col,
            dst_max_row,
            dst_max_col,
        );
        clear_rect(
            &mut self.background,
            src_min_row,
            src_min_col,
            src_max_row,
            src_max_col,
        );
        clear_rect(
            &mut self.background,
            dst_min_row,
            dst_min_col,
            dst_max_row,
            dst_max_col,
        );
        clear_rect(
            &mut self.foreground,
            src_min_row,
            src_min_col,
            src_max_row,
            src_max_col,
        );
        clear_rect(
            &mut self.foreground,
            dst_min_row,
            dst_min_col,
            dst_max_row,
            dst_max_col,
        );
        clear_rect(
            &mut self.bases,
            src_min_row,
            src_min_col,
            src_max_row,
            src_max_col,
        );
        clear_rect(
            &mut self.bases,
            dst_min_row,
            dst_min_col,
            dst_max_row,
            dst_max_col,
        );
        for ((row, col), payload) in moved {
            if let Some(input) = payload.input {
                cells.insert((row, col), input);
            }
            if payload.border != 0 {
                self.borders.insert((row, col), payload.border);
            }
            if let Some(color) = payload.background {
                self.background.insert((row, col), color);
            }
            if let Some(color) = payload.foreground {
                self.foreground.insert((row, col), color);
            }
            if let Some(id) = payload.base {
                self.bases.insert((row, col), id);
            }
        }
        self.cells = cells;
        true
    }

    fn capture(&self) -> SheetSnapshot {
        SheetSnapshot {
            rows: self.rows,
            columns: self.columns,
            sheet: self.to_json(),
        }
    }

    fn restore(&mut self, snapshot: SheetSnapshot) {
        self.rows = snapshot.rows;
        self.columns = snapshot.columns;
        self.from_json(&snapshot.sheet);
        self.rows = snapshot.rows;
        self.columns = snapshot.columns;
        self.prune_outside();
    }

    fn prune_outside(&mut self) {
        let rows = self.rows;
        let columns = self.columns;
        self.cells
            .retain(|&(row, col), _| row < rows && col < columns);
        self.borders
            .retain(|&(row, col), _| row < rows && col < columns);
        self.background
            .retain(|&(row, col), _| row < rows && col < columns);
        self.foreground
            .retain(|&(row, col), _| row < rows && col < columns);
        self.bases
            .retain(|&(row, col), _| row < rows && col < columns);
    }

    fn rewrite_formulas(&mut self, shift: impl Fn(&str) -> String) {
        for cell in self.cells.values_mut() {
            if cell.kind == CellKind::Formula {
                cell.raw = keep_formula(&cell.raw, &shift);
            }
        }
    }

    fn load_cells(&mut self, cells: &[Value]) {
        for entry in cells {
            let Some((row, col)) = entry_position(entry) else {
                continue;
            };
            let kind = kind_from(entry.get("kind").and_then(Value::as_str).unwrap_or(""));
            let raw = json_string(entry, "raw");
            let rate_id = normalize_rate_id(&json_rate_id(entry));
            let rate_name = json_string(entry, "currencyName");
            self.ensure(row, col);
            self.cells.insert(
                (row, col),
                Input {
                    kind,
                    raw,
                    rate_id,
                    rate_name,
                },
            );
        }
    }

    fn load_borders(&mut self, borders: &[Value]) {
        for entry in borders {
            let Some((row, col)) = entry_position(entry) else {
                continue;
            };
            let mask = entry.get("mask").and_then(Value::as_i64).unwrap_or(0);
            if mask <= 0 {
                continue;
            }
            self.ensure(row, col);
            self.store_border(row, col, mask as u8);
        }
    }

    fn load_colors(&mut self, colors: &[Value]) {
        for entry in colors {
            let Some((row, col)) = entry_position(entry) else {
                continue;
            };
            let background = parse_color(&json_string(entry, "bg"));
            let foreground = parse_color(&json_string(entry, "fg"));
            if background.is_none() && foreground.is_none() {
                continue;
            }
            self.ensure(row, col);
            if let Some(color) = background {
                self.background.insert((row, col), color);
            }
            if let Some(color) = foreground {
                self.foreground.insert((row, col), color);
            }
        }
    }

    fn load_bases(&mut self, bases: &[Value]) {
        for entry in bases {
            let Some((row, col)) = entry_position(entry) else {
                continue;
            };
            let rate_id = normalize_rate_id(&json_rate_id(entry));
            if rate_id.is_empty() {
                continue;
            }
            self.ensure(row, col);
            self.bases.insert((row, col), rate_id);
        }
    }

    fn contains(&self, row: i32, col: i32) -> bool {
        row >= 0 && col >= 0 && row < self.rows && col < self.columns
    }

    fn ensure(&mut self, row: i32, col: i32) {
        self.rows = self.rows.max(row + 1);
        self.columns = self.columns.max(col + 1);
    }

    fn store_border(&mut self, row: i32, col: i32, mask: u8) {
        if mask == 0 {
            self.borders.remove(&(row, col));
        } else {
            self.borders.insert((row, col), mask);
        }
    }

    fn effective_base(&self, row: i32, col: i32) -> String {
        self.bases
            .get(&(row, col))
            .filter(|id| !id.is_empty())
            .cloned()
            .unwrap_or_else(|| self.base_id.clone())
    }

    fn format_number(&self, value: f64) -> String {
        format_number(value, self.decimals)
    }

    fn rate_in_base(&self, rate_id: &str, base_id: Option<&str>) -> Option<f64> {
        if !self.rates_valid || rate_id.is_empty() {
            return None;
        }
        let quote = self.rates.get(rate_id)?;
        let base_id = base_id.filter(|id| !id.is_empty()).unwrap_or(&self.base_id);
        let base_value = self
            .rates
            .get(base_id)
            .map(|rate| rate.primary)
            .unwrap_or(0.0);
        if base_value <= 0.0 {
            return Some(quote.primary);
        }
        Some(quote.primary / base_value)
    }

    fn convert(&self, value: f64, from_id: &str, to_id: &str) -> Option<f64> {
        if from_id == to_id {
            return Some(value);
        }
        if !self.rates_valid {
            return None;
        }
        let from_value = self
            .rates
            .get(from_id)
            .map(|rate| rate.primary)
            .unwrap_or(0.0);
        let to_value = self
            .rates
            .get(to_id)
            .map(|rate| rate.primary)
            .unwrap_or(0.0);
        if to_value <= 0.0 {
            return Some(value);
        }
        Some(value * (from_value / to_value))
    }

    fn resolve_value(
        &self,
        row: i32,
        col: i32,
        visiting: &RefCell<HashSet<String>>,
        target: &str,
    ) -> Option<f64> {
        let key = cell_reference(row, col);
        if key.is_empty() {
            return None;
        }
        if !visiting.borrow_mut().insert(key.clone()) {
            return None;
        }
        let value = self.value_of(row, col, visiting, target);
        visiting.borrow_mut().remove(&key);
        value
    }

    fn value_of(
        &self,
        row: i32,
        col: i32,
        visiting: &RefCell<HashSet<String>>,
        target: &str,
    ) -> Option<f64> {
        let copied = self
            .cells
            .get(&(row, col))
            .map(|cell| (cell.kind, cell.raw.clone(), cell.rate_id.clone()));
        let Some((kind, raw, rate_id)) = copied else {
            return None;
        };
        let source = self.effective_base(row, col);
        match kind {
            CellKind::Empty | CellKind::Text => None,
            CellKind::Number => parse_number(&raw),
            CellKind::Rate => {
                let value = self.rate_in_base(&rate_id, Some(&source))?;
                self.convert(value, &source, target)
            }
            CellKind::Formula => {
                let result = evaluate_formula(&raw, &|ref_row, ref_col| {
                    self.resolve_value(ref_row, ref_col, visiting, target)
                });
                if result.ok {
                    Some(result.value)
                } else {
                    None
                }
            }
        }
    }
}

fn blank_input() -> Input {
    Input {
        kind: CellKind::Empty,
        raw: String::new(),
        rate_id: String::new(),
        rate_name: String::new(),
    }
}

pub fn format_number(value: f64, places: i32) -> String {
    if !value.is_finite() {
        return "#ERR".to_string();
    }
    let places = places.clamp(0, 8) as usize;
    let mut text = format!("{value:.places$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn parse_number(text: &str) -> Option<f64> {
    let value = text.parse::<f64>().ok()?;
    if text.eq_ignore_ascii_case("nan")
        || text.eq_ignore_ascii_case("+nan")
        || text.eq_ignore_ascii_case("-nan")
    {
        return None;
    }
    Some(value)
}

fn normalize_rate_id(rate_id: &str) -> String {
    if rate_id.contains(':') {
        rate_id.to_string()
    } else {
        format!("currency:{rate_id}")
    }
}

fn rate_item_id(rate_id: &str) -> &str {
    match rate_id.split_once(':') {
        Some((_, item)) => item,
        None => rate_id,
    }
}

fn kind_name(kind: CellKind) -> &'static str {
    match kind {
        CellKind::Empty => "empty",
        CellKind::Number => "number",
        CellKind::Text => "text",
        CellKind::Rate => "api",
        CellKind::Formula => "formula",
    }
}

fn kind_from(name: &str) -> CellKind {
    match name {
        "number" => CellKind::Number,
        "text" => CellKind::Text,
        "api" => CellKind::Rate,
        "formula" => CellKind::Formula,
        _ => CellKind::Empty,
    }
}

fn entry_position(entry: &Value) -> Option<(i32, i32)> {
    let row = entry.get("row").and_then(Value::as_i64)?;
    let col = entry.get("col").and_then(Value::as_i64)?;
    if row < 0 || col < 0 || row > i32::MAX as i64 || col > i32::MAX as i64 {
        return None;
    }
    Some((row as i32, col as i32))
}

fn json_string(entry: &Value, key: &str) -> String {
    entry
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn json_rate_id(entry: &Value) -> String {
    let Some(value) = entry.get("currencyId") else {
        return String::new();
    };
    if let Some(text) = value.as_str() {
        return text.to_string();
    }
    if let Some(number) = value.as_i64() {
        return number.to_string();
    }
    if let Some(number) = value.as_u64() {
        return number.to_string();
    }
    String::new()
}

fn parse_color(text: &str) -> Option<String> {
    let text = text.trim();
    if !text.starts_with('#') {
        return None;
    }
    let hex = &text[1..];
    let expanded = if hex.len() == 3 {
        let bytes = hex.as_bytes();
        format!(
            "{}{}{}{}{}{}",
            bytes[0] as char,
            bytes[0] as char,
            bytes[1] as char,
            bytes[1] as char,
            bytes[2] as char,
            bytes[2] as char
        )
    } else if hex.len() == 6 {
        hex.to_string()
    } else {
        return None;
    };
    if !expanded.chars().all(|symbol| symbol.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", expanded.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_sheet_formats_formulas_rates_and_saved_cells() {
        assert_eq!(format_number(0.0, 4), "0");
        assert_eq!(format_number(5.0, 4), "5");
        assert_eq!(format_number(1.5, 4), "1.5");
        assert_eq!(format_number(f64::INFINITY, 4), "#ERR");

        let mut sheet = PriceSheet::new();
        assert!(sheet.rows() == 20 && sheet.columns() == 8);
        assert!(!sheet.edit(20, 0, "1"));
        assert!(sheet.edit(0, 0, "  1.50 "));
        assert!(sheet.edit(0, 1, "note"));
        assert!(sheet.edit(1, 0, "=A1+1"));
        assert!(sheet.edit(1, 1, "=1/0"));
        assert!(sheet.edit(2, 0, "=A3"));
        let number = sheet.view(0, 0);
        assert_eq!(number.kind, CellKind::Number);
        assert_eq!(number.display, "1.5");
        assert_eq!(number.edit, "1.50");
        assert_eq!(sheet.view(0, 1).display, "note");
        assert_eq!(sheet.view(1, 0).display, "2.5");
        assert_eq!(sheet.view(1, 1).display, "#DIV/0!");
        assert_eq!(sheet.view(1, 1).error, FormulaError::DivZero);
        assert_eq!(sheet.view(2, 0).display, "#REF!");
        assert!(sheet.edit(2, 0, ""));
        assert_eq!(sheet.view(2, 0).display, "");

        assert!(sheet.bind_rate(3, 0, "chaos", "Chaos"));
        assert!(sheet.set_cell_base(3, 0, "exalted"));
        sheet.set_base_id("chaos");
        sheet.set_rates(
            true,
            vec![
                ("currency:exalted".to_string(), "Exalted".to_string(), 10.0),
                ("currency:chaos".to_string(), "Chaos Orb".to_string(), 1.0),
            ],
        );
        assert_eq!(sheet.base_id(), "currency:chaos");
        let rate = sheet.view(3, 0);
        assert_eq!(rate.display, "0.1");
        assert_eq!(rate.edit, "Chaos Orb");
        assert!(sheet.edit(3, 1, "=A4"));
        assert_eq!(sheet.view(3, 1).display, "1");

        let mut legacy = PriceSheet::new();
        legacy.set_base_id("divine");
        legacy.set_rates(true, vec![("currency:aaa".to_string(), String::new(), 2.0)]);
        assert_eq!(legacy.base_id(), "currency:aaa");

        assert!(sheet.apply_border(0, 0, 1, 1, BorderPreset::Outside));
        assert_eq!(sheet.border(0, 0), 1 | 8);
        assert_eq!(sheet.border(1, 1), 4 | 2);
        assert!(!sheet.apply_border(4, 4, 4, 4, BorderPreset::Inside));
        assert_eq!(sheet.border(4, 4), 0);
        sheet.set_color(0, 0, Some("#F00"), Some("#00ff00"));

        let saved = sheet.to_json();
        assert_eq!(saved["version"], 4);
        assert_eq!(saved["cells"][0]["kind"], "number");
        assert_eq!(saved["colors"][0]["bg"], "#ff0000");
        assert_eq!(saved["colors"][0]["fg"], "#00ff00");
        assert_eq!(
            saved["cellBaseCurrencies"][0]["currencyId"],
            "currency:exalted"
        );

        let cells_only = {
            let mut plain = PriceSheet::new();
            plain.edit(1, 0, "2");
            plain.edit(0, 0, "1");
            plain.to_json()
        };
        assert!(cells_only.is_array());
        assert_eq!(cells_only[0]["row"], 0);
        assert_eq!(cells_only[1]["raw"], "2");

        let mut loaded = PriceSheet::new();
        loaded.edit(0, 0, "keep");
        loaded.from_json(&saved);
        assert_eq!(loaded.view(0, 0).display, "1.5");
        assert_eq!(loaded.view(3, 0).kind, CellKind::Rate);
        assert_eq!(loaded.border(0, 0), 1 | 8);
        assert_eq!(loaded.view(3, 1).edit, "=A4");

        let mut numbered = PriceSheet::new();
        numbered.from_json(&json!([{
            "row": 0,
            "col": 0,
            "kind": "api",
            "raw": "",
            "currencyId": 12,
            "currencyName": "Old"
        }]));
        assert_eq!(numbered.view(0, 0).edit, "Old");
        let stored = numbered.to_json();
        assert_eq!(stored[0]["currencyId"], "currency:12");
    }

    #[test]
    fn price_sheet_moves_rows_and_restores_the_copied_sheet() {
        let mut sheet = PriceSheet::new();
        assert!(!sheet.insert_row(-1));
        assert!(!sheet.delete_rows(0, 19));
        assert!(sheet.edit(0, 0, "5"));
        assert!(sheet.edit(1, 0, "=A1"));
        sheet.set_color(0, 0, Some("#112233"), None);
        assert!(sheet.apply_border(0, 0, 0, 0, BorderPreset::Outside));
        assert!(sheet.edit(0, 2, "=A1"));
        sheet.push_undo();
        assert!(sheet.insert_row(0));
        assert_eq!(sheet.rows(), 21);
        assert_eq!(sheet.view(0, 0).display, "");
        assert_eq!(sheet.view(1, 0).display, "5");
        assert_eq!(sheet.view(2, 0).display, "5");
        assert_eq!(sheet.view(2, 0).edit, "=A2");
        sheet.undo();
        assert_eq!(sheet.rows(), 20);
        assert_eq!(sheet.view(0, 0).display, "5");
        assert_eq!(sheet.view(1, 0).edit, "=A1");
        sheet.redo();
        assert_eq!(sheet.view(2, 0).edit, "=A2");
        sheet.undo();

        sheet.push_undo();
        assert!(sheet.delete_rows(0, 0));
        assert_eq!(sheet.rows(), 19);
        assert_eq!(sheet.view(0, 0).display, "#REF!");
        sheet.undo();

        sheet.push_undo();
        assert!(sheet.insert_column(0));
        assert_eq!(sheet.columns(), 9);
        assert_eq!(sheet.view(0, 1).display, "5");
        assert_eq!(sheet.view(1, 1).edit, "=B1");
        sheet.undo();

        sheet.push_undo();
        assert!(!sheet.move_cells(0, 0, 0, 0, 0, 0));
        assert!(sheet.move_cells(0, 0, 0, 0, 2, 0));
        assert_eq!(sheet.view(0, 0).display, "");
        assert_eq!(sheet.border(0, 0), 0);
        assert_eq!(sheet.view(2, 0).display, "5");
        assert_eq!(sheet.border(2, 0), 1 | 2 | 4 | 8);
        assert_eq!(sheet.view(1, 0).edit, "=A3");
        assert_eq!(sheet.view(0, 2).edit, "=A3");
        assert_eq!(sheet.view(0, 2).display, "5");
        sheet.undo();
        assert_eq!(sheet.view(0, 0).display, "5");
        assert_eq!(sheet.view(1, 0).edit, "=A1");

        let mut depth = PriceSheet::new();
        for step in 0..101 {
            depth.push_undo();
            assert!(depth.edit(0, 0, &step.to_string()));
        }
        for _ in 0..100 {
            depth.undo();
        }
        assert_eq!(depth.view(0, 0).edit, "0");
        assert!(!depth.can_undo());
        depth.redo();
        assert_eq!(depth.view(0, 0).edit, "1");
    }
}
