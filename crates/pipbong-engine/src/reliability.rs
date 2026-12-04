//! Formula checks and project-file history. The workflow engine and template cache stay in C++.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use pipbong_model::{project_from_str, project_to_string, LoadOptions, Project};

use crate::workspace_history::sha256;

const MAX_SNAPSHOTS: usize = 8;
static HISTORY_WRITE: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FormulaError {
    None,
    Ref,
    DivZero,
    Parse,
}

#[derive(Clone, Copy, Debug)]
pub struct FormulaResult {
    pub ok: bool,
    pub value: f64,
    pub error: FormulaError,
}

pub fn evaluate_formula(
    expression: &str,
    resolve: &dyn Fn(i32, i32) -> Option<f64>,
) -> FormulaResult {
    if expression.to_ascii_lowercase().contains("#ref!") {
        return failed(FormulaError::Ref);
    }
    let trimmed = expression.trim();
    let body = trimmed.strip_prefix('=').map(str::trim).unwrap_or(trimmed);
    if body.is_empty() {
        return failed(FormulaError::Parse);
    }
    match (Parser {
        input: body.as_bytes(),
        pos: 0,
        resolve,
    })
    .parse_complete()
    {
        Ok(value) => FormulaResult {
            ok: true,
            value,
            error: FormulaError::None,
        },
        Err(error) => failed(error),
    }
}

fn failed(error: FormulaError) -> FormulaResult {
    FormulaResult {
        ok: false,
        value: 0.0,
        error,
    }
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
    resolve: &'a dyn Fn(i32, i32) -> Option<f64>,
}

impl<'a> Parser<'a> {
    fn parse_complete(&mut self) -> Result<f64, FormulaError> {
        let value = self.parse_expression()?;
        self.skip();
        if self.pos != self.input.len() || !value.is_finite() {
            return Err(FormulaError::Parse);
        }
        Ok(value)
    }

    fn parse_expression(&mut self) -> Result<f64, FormulaError> {
        let mut value = self.parse_term()?;
        loop {
            self.skip();
            if self.eat(b'+') {
                value += self.parse_term()?;
            } else if self.eat(b'-') {
                value -= self.parse_term()?;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn parse_term(&mut self) -> Result<f64, FormulaError> {
        let mut value = self.parse_factor()?;
        loop {
            self.skip();
            if self.eat(b'*') {
                value *= self.parse_factor()?;
            } else if self.eat(b'/') {
                let rhs = self.parse_factor()?;
                if rhs.abs() < 1e-15 {
                    return Err(FormulaError::DivZero);
                }
                value /= rhs;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn parse_factor(&mut self) -> Result<f64, FormulaError> {
        self.skip();
        if self.eat(b'+') {
            return self.parse_factor();
        }
        if self.eat(b'-') {
            return Ok(-self.parse_factor()?);
        }
        if self.eat(b'(') {
            let value = self.parse_expression()?;
            self.skip();
            if !self.eat(b')') {
                return Err(FormulaError::Parse);
            }
            return Ok(value);
        }
        if self
            .peek()
            .is_some_and(|byte| byte.is_ascii_digit() || byte == b'.')
        {
            return self.parse_number();
        }
        if self.peek().is_some_and(|byte| byte.is_ascii_alphabetic()) {
            return self.parse_cell();
        }
        Err(FormulaError::Parse)
    }

    fn parse_number(&mut self) -> Result<f64, FormulaError> {
        self.skip();
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|byte| byte.is_ascii_digit() || byte == b'.')
        {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(FormulaError::Parse);
        }
        let token = std::str::from_utf8(&self.input[start..self.pos]).unwrap_or("");
        let mut end = token.len();
        while end > 0 && token[..end].parse::<f64>().is_err() {
            end -= 1;
        }
        if end == 0 || end != token.len() {
            return Err(FormulaError::Parse);
        }
        let value = token.parse::<f64>().map_err(|_| FormulaError::Parse)?;
        if !value.is_finite() {
            return Err(FormulaError::Parse);
        }
        Ok(value)
    }

    fn parse_cell(&mut self) -> Result<f64, FormulaError> {
        let start = self.pos;
        while self.peek().is_some_and(|byte| byte.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let col_end = self.pos;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
        if col_end == start || self.pos == col_end {
            return Err(FormulaError::Parse);
        }
        let text = std::str::from_utf8(&self.input[start..self.pos])
            .unwrap_or("")
            .to_ascii_uppercase();
        let (row, col) = cell_address(&text).ok_or(FormulaError::Ref)?;
        (self.resolve)(row, col).ok_or(FormulaError::Ref)
    }

    fn skip(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, expected: u8) -> bool {
        self.skip();
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }
}

pub fn history_directory(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(format!("{text}.history"))
}

pub fn snapshots(path: &Path) -> Vec<PathBuf> {
    let directory = history_directory(path);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let file_path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let meta = match fs::symlink_metadata(&file_path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        if name.starts_with("snapshot-") && name.ends_with(".json") {
            paths.push(file_path);
        }
    }
    paths.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    paths
}

fn preserve_before_save(path: &Path, replacement: &[u8]) -> bool {
    let _guard = HISTORY_WRITE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if !path.exists() {
        return true;
    }
    let previous = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    if previous.as_slice() == replacement || !json_object(&previous) {
        return true;
    }
    let hash = &sha256(&previous)[..12];
    let existing = snapshots(path);
    let suffix = format!("-{hash}.json");
    if existing
        .iter()
        .any(|snapshot| snapshot.to_string_lossy().ends_with(&suffix))
    {
        return true;
    }
    let directory = history_directory(path);
    if fs::create_dir_all(&directory).is_err() {
        return false;
    }
    let mut stamp = unix_now_ms();
    if let Some(latest) = existing.first().and_then(|path| stamp_ms(path)) {
        if latest >= stamp {
            stamp = latest + 1;
        }
    }
    let filename = format!("snapshot-{}-{hash}.json", format_utc(stamp));
    let destination = directory.join(filename);
    if !write_atomic(&destination, &previous) {
        return false;
    }
    for stale in snapshots(path).into_iter().skip(MAX_SNAPSHOTS) {
        let _ = fs::remove_file(stale);
    }
    true
}

fn json_object(bytes: &[u8]) -> bool {
    let text = std::str::from_utf8(bytes).unwrap_or("").trim();
    text.starts_with('{') && text.ends_with('}') && braces_balance(text)
}

fn braces_balance(text: &str) -> bool {
    let mut depth = 0i32;
    let mut quote = false;
    let mut escape = false;
    for byte in text.bytes() {
        if quote {
            if escape {
                escape = false;
            } else if byte == b'\\' {
                escape = true;
            } else if byte == b'"' {
                quote = false;
            }
            continue;
        }
        match byte {
            b'"' => quote = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !quote
}

pub fn save_project(project: &Project, path: &Path, directory: &str) -> bool {
    if project.project_directory() != directory {
        return false;
    }
    let Ok(text) = project_to_string(project) else {
        return false;
    };
    let bytes = text.into_bytes();
    if path.is_dir() {
        return false;
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    if !directory.is_empty() && fs::create_dir_all(directory).is_err() {
        return false;
    }
    let temporary = temporary_path(path);
    if !write_atomic(&temporary, &bytes) {
        return false;
    }
    if !preserve_before_save(path, &bytes) {
        let _ = fs::remove_file(&temporary);
        return false;
    }
    if fs::rename(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
        return false;
    }
    true
}

pub fn load_project(path: &Path, directory_out: Option<&mut String>) -> Option<Project> {
    let text = fs::read_to_string(path).ok()?;
    let project = project_from_str(&text, LoadOptions::default()).ok()?;
    if let Some(slot) = directory_out {
        let stored = project.project_directory();
        if stored.is_empty() {
            if let Some(parent) = path.parent() {
                *slot = parent.to_string_lossy().into_owned();
            }
        } else {
            *slot = stored.to_string();
        }
    }
    Some(project)
}

fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project.json".to_string());
    let nanos = unix_now_ms();
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(".{name}.{nanos}.tmp"))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> bool {
    let temporary = temporary_path(path);
    let mut file = match File::create(&temporary) {
        Ok(file) => file,
        Err(_) => return false,
    };
    if file.write_all(bytes).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&temporary);
        return false;
    }
    drop(file);
    if fs::rename(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
        return false;
    }
    true
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn format_utc(ms: i64) -> String {
    let day = ms.div_euclid(86_400_000);
    let tod = ms.rem_euclid(86_400_000) as u32;
    let (year, month, day) = civil_from_days(day);
    let hour = tod / 3_600_000;
    let minute = (tod % 3_600_000) / 60_000;
    let second = (tod % 60_000) / 1000;
    let milli = tod % 1000;
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}{milli:03}Z")
}

fn stamp_ms(path: &Path) -> Option<i64> {
    let name = path.file_name()?.to_str()?;
    let stamp = name.get(9..28)?;
    let year: i32 = stamp.get(0..4)?.parse().ok()?;
    let month: u32 = stamp.get(4..6)?.parse().ok()?;
    let day: u32 = stamp.get(6..8)?.parse().ok()?;
    if stamp.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let hour: i64 = stamp.get(9..11)?.parse().ok()?;
    let minute: i64 = stamp.get(11..13)?.parse().ok()?;
    let second: i64 = stamp.get(13..15)?.parse().ok()?;
    let milli: i64 = stamp.get(15..18)?.parse().ok()?;
    if stamp.as_bytes().get(18) != Some(&b'Z') {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(((days * 86_400) + hour * 3_600 + minute * 60 + second) * 1000 + milli)
}

fn days_from_civil(mut year: i32, month: u32, day: u32) -> i64 {
    year -= if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_adj = if month > 2 {
        month as i32 - 3
    } else {
        month as i32 + 9
    };
    let day_of_year = ((153 * month_adj + 2) / 5) as u64 + day as u64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era as i64 * 146097 + day_of_era as i64 - 719468
}

/// `A1` is row 0, column 0. Only a trimmed uppercase letter run plus a positive row number counts.
pub fn cell_address(reference: &str) -> Option<(i32, i32)> {
    let text = reference.trim().to_ascii_uppercase();
    let bytes = text.as_bytes();
    let mut split = 0;
    while split < bytes.len() && bytes[split].is_ascii_uppercase() {
        split += 1;
    }
    if split == 0 || split == bytes.len() {
        return None;
    }
    let digits = &text[split..];
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let row_number: i32 = digits.parse().ok()?;
    if row_number <= 0 {
        return None;
    }
    let mut column: i32 = 0;
    for byte in text[..split].bytes() {
        column = column
            .checked_mul(26)?
            .checked_add(i32::from(byte - b'A') + 1)?;
    }
    Some((row_number - 1, column - 1))
}

/// Column 0 is `A`, column 26 is `AA`. A negative row or column is blank.
pub fn cell_reference(row: i32, col: i32) -> String {
    if row < 0 || col < 0 {
        return String::new();
    }
    let mut column_number = i64::from(col) + 1;
    let mut letters = Vec::new();
    while column_number > 0 {
        let remainder = ((column_number - 1) % 26) as u8;
        letters.push(b'A' + remainder);
        column_number = (column_number - 1) / 26;
    }
    letters.reverse();
    let mut name = String::from_utf8(letters).unwrap_or_default();
    name.push_str(&(row + 1).to_string());
    name
}

pub fn format_cell_range(min_row: i32, min_col: i32, max_row: i32, max_col: i32) -> String {
    if min_row < 0 || min_col < 0 || max_row < min_row || max_col < min_col {
        return String::new();
    }
    let top_left = cell_reference(min_row, min_col);
    if min_row == max_row && min_col == max_col {
        return top_left;
    }
    format!("{top_left}:{}", cell_reference(max_row, max_col))
}

/// Uppercase cell names in first-seen order. A repeated name is kept once.
pub fn collect_cell_references(expression: &str) -> Vec<(i32, i32)> {
    let upper = expression.to_ascii_uppercase();
    let mut seen = Vec::new();
    let mut references = Vec::new();
    for span in formula_spans(&upper) {
        let name = &upper[span.start..span.end];
        if seen.iter().any(|kept: &&str| *kept == name) {
            continue;
        }
        seen.push(name);
        references.push((span.row, span.col));
    }
    references
}

pub fn shift_formula_references(formula: &str, delta_row: i32, delta_col: i32) -> String {
    if delta_row == 0 && delta_col == 0 {
        return formula.to_string();
    }
    rewrite_formula(formula, |row, col| {
        Some((
            row.checked_add(delta_row).unwrap_or(i32::MIN),
            col.checked_add(delta_col).unwrap_or(i32::MIN),
        ))
    })
}

pub fn shift_formula_references_at_or_after(
    formula: &str,
    min_row: i32,
    min_col: i32,
    delta_row: i32,
    delta_col: i32,
) -> String {
    if delta_row == 0 && delta_col == 0 {
        return formula.to_string();
    }
    rewrite_formula(formula, |mut row, mut col| {
        if min_row >= 0 && row >= min_row {
            row = row.checked_add(delta_row).unwrap_or(i32::MIN);
        }
        if min_col >= 0 && col >= min_col {
            col = col.checked_add(delta_col).unwrap_or(i32::MIN);
        }
        Some((row, col))
    })
}

pub fn shift_formula_references_in_region(
    formula: &str,
    region_min_row: i32,
    region_min_col: i32,
    region_max_row: i32,
    region_max_col: i32,
    delta_row: i32,
    delta_col: i32,
) -> String {
    if delta_row == 0 && delta_col == 0 {
        return formula.to_string();
    }
    rewrite_formula(formula, |row, col| {
        if row < region_min_row
            || row > region_max_row
            || col < region_min_col
            || col > region_max_col
        {
            return Some((row, col));
        }
        Some((
            row.checked_add(delta_row).unwrap_or(i32::MIN),
            col.checked_add(delta_col).unwrap_or(i32::MIN),
        ))
    })
}

pub fn shift_formula_references_for_row_delete(
    formula: &str,
    delete_min_row: i32,
    delete_max_row: i32,
) -> String {
    if delete_min_row > delete_max_row {
        return formula.to_string();
    }
    let delete_count = delete_max_row - delete_min_row + 1;
    rewrite_formula(formula, |row, col| {
        if row >= delete_min_row && row <= delete_max_row {
            return None;
        }
        if row > delete_max_row {
            return Some((row.checked_sub(delete_count).unwrap_or(i32::MIN), col));
        }
        Some((row, col))
    })
}

pub fn shift_formula_references_for_column_delete(
    formula: &str,
    delete_min_col: i32,
    delete_max_col: i32,
) -> String {
    if delete_min_col > delete_max_col {
        return formula.to_string();
    }
    let delete_count = delete_max_col - delete_min_col + 1;
    rewrite_formula(formula, |row, col| {
        if col >= delete_min_col && col <= delete_max_col {
            return None;
        }
        if col > delete_max_col {
            return Some((row, col.checked_sub(delete_count).unwrap_or(i32::MIN)));
        }
        Some((row, col))
    })
}

struct FormulaSpan {
    start: usize,
    end: usize,
    row: i32,
    col: i32,
}

fn is_formula_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn formula_boundary(bytes: &[u8], index: usize) -> bool {
    let left = index > 0 && is_formula_word(bytes[index - 1]);
    let right = index < bytes.len() && is_formula_word(bytes[index]);
    left != right
}

fn formula_spans(formula: &str) -> Vec<FormulaSpan> {
    let bytes = formula.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if !formula_boundary(bytes, index) || !bytes[index].is_ascii_uppercase() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        while end < bytes.len() && bytes[end].is_ascii_uppercase() {
            end += 1;
        }
        let letters_end = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == letters_end || !formula_boundary(bytes, end) {
            index += 1;
            continue;
        }
        let token = &formula[start..end];
        if let Some((row, col)) = cell_address(token) {
            spans.push(FormulaSpan {
                start,
                end,
                row,
                col,
            });
            index = end;
        } else {
            index += 1;
        }
    }
    spans
}

/// `None` from the mapper is a broken reference. A shifted name above the sheet clears the formula.
fn rewrite_formula(formula: &str, shift: impl Fn(i32, i32) -> Option<(i32, i32)>) -> String {
    let spans = formula_spans(formula);
    let mut pieces: Vec<(usize, usize, String)> = Vec::new();
    for span in spans {
        let replacement = match shift(span.row, span.col) {
            None => "#REF!".to_string(),
            Some((row, col)) => {
                if row < 0 || col < 0 {
                    return String::new();
                }
                let name = cell_reference(row, col);
                if name.is_empty() {
                    return String::new();
                }
                name
            }
        };
        pieces.push((span.start, span.end, replacement));
    }
    let mut result = formula.to_string();
    for (start, end, text) in pieces.into_iter().rev() {
        result.replace_range(start..end, &text);
    }
    result
}

fn civil_from_days(day_index: i64) -> (i32, u32, u32) {
    let z = day_index + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let day_of_era = (z - era * 146097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let year = year_of_era as i32 + era as i32 * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    (
        year + if month <= 2 { 1 } else { 0 },
        month as u32,
        day as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{ReleaseInfo, UpdateChecker};
    use crate::workspace_history::sha256;

    fn expect(ok: bool, label: &str) {
        if !ok {
            panic!("Reliability FAIL: {label}");
        }
    }

    #[test]
    fn formulas_history_and_digests_keep_the_last_good_project() {
        let payload = b"verified-update";
        let mut release = ReleaseInfo {
            version: "1".into(),
            download_url: String::new(),
            notes: String::new(),
            asset_size: payload.len() as i64,
            sha256: sha256(payload),
        };
        expect(
            UpdateChecker::verify(&release, payload),
            "verified update payload",
        );
        expect(
            !UpdateChecker::verify(&release, b"verified-updatex"),
            "wrong update size rejected",
        );
        release.sha256 = "0".repeat(64);
        expect(
            !UpdateChecker::verify(&release, payload),
            "wrong update digest rejected",
        );
        release.sha256.clear();
        expect(
            !UpdateChecker::verify(&release, payload),
            "missing update digest rejected",
        );

        let none = |_: i32, _: i32| None;
        let valid = evaluate_formula("=2+3*4  ", &none);
        expect(valid.ok && valid.value == 14.0, "valid formula");
        for text in ["=1+2garbage", "=1 2", "=1..2", "=1/0"] {
            expect(
                !evaluate_formula(text, &none).ok,
                "invalid formula rejected",
            );
        }

        let root = std::env::temp_dir().join(format!(
            "pipbong-reliability-{}-{}",
            std::process::id(),
            unix_now_ms()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("project.json");
        let directory = root.to_string_lossy().into_owned();
        for document in [
            "{",
            "[]",
            "{\"features\":false}",
            "{\"version\":2}",
            "{\"features\":[{\"repeatCount\":\"oops\"}]}",
        ] {
            fs::write(&path, document).unwrap();
            let mut remembered = "unchanged".to_string();
            let loaded = load_project(&path, Some(&mut remembered));
            expect(
                loaded.is_none() && remembered == "unchanged",
                "invalid project fails without mutating output",
            );
        }

        let mut project = Project::new();
        project.add_feature("roundtrip");
        project.set_project_directory(&directory);
        expect(
            save_project(&project, &path, &directory),
            "atomic project save",
        );
        let loaded = load_project(&path, None);
        expect(
            loaded.as_ref().is_some_and(|project| {
                project.feature_count() == 1
                    && project
                        .feature_at(0)
                        .is_some_and(|feature| feature.name() == "roundtrip")
            }),
            "project roundtrip",
        );
        expect(
            !save_project(&project, &root, &directory),
            "save to directory fails",
        );
        for index in 0..12 {
            project
                .feature_at_mut(0)
                .unwrap()
                .set_name(format!("version-{index}"));
            expect(
                save_project(&project, &path, &directory),
                "save with recovery snapshot",
            );
        }
        let history = snapshots(&path);
        expect(history.len() == MAX_SNAPSHOTS, "history retention limit");
        let previous = load_project(&history[0], None);
        expect(
            previous
                .as_ref()
                .and_then(|project| project.feature_at(0))
                .is_some_and(|feature| feature.name() == "version-10"),
            "most recent snapshot ordered correctly",
        );
        expect(
            save_project(previous.as_ref().unwrap(), &path, &directory),
            "restore snapshot safely",
        );
        let restored = load_project(&path, None);
        expect(
            restored
                .as_ref()
                .and_then(|project| project.feature_at(0))
                .is_some_and(|feature| feature.name() == "version-10"),
            "restored content",
        );
        let original_retained = snapshots(&path).iter().any(|snapshot| {
            load_project(snapshot, None)
                .and_then(|project| {
                    project
                        .feature_at(0)
                        .map(|feature| feature.name().to_string())
                })
                .is_some_and(|name| name == "version-11")
        });
        expect(original_retained, "pre-restore version preserved");

        let blocked = root.join("blocked.json");
        expect(
            save_project(&project, &blocked, &directory),
            "blocked baseline",
        );
        fs::write(history_directory(&blocked), "not a directory").unwrap();
        project
            .feature_at_mut(0)
            .unwrap()
            .set_name("must-not-replace");
        expect(
            !save_project(&project, &blocked, &directory),
            "history failure aborts save",
        );
        let unchanged = load_project(&blocked, None);
        expect(
            unchanged
                .as_ref()
                .and_then(|project| project.feature_at(0))
                .is_some_and(|feature| feature.name() == "version-11"),
            "history failure preserves current file",
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn formula_references_follow_copies_inserts_and_deletes() {
        expect(
            cell_address(" a01 ") == Some((0, 0)),
            "leading zero is row one",
        );
        expect(cell_address("AA1") == Some((0, 26)), "column AA");
        expect(cell_address("A0").is_none(), "row zero is not a cell");
        expect(cell_reference(0, 26) == "AA1", "column 26 prints AA");
        expect(format_cell_range(0, 0, 0, 0) == "A1", "one cell range");
        expect(format_cell_range(0, 0, 1, 2) == "A1:C2", "rectangle range");
        expect(
            format_cell_range(-1, 0, 0, 0).is_empty(),
            "bad range is blank",
        );
        expect(
            collect_cell_references("a1+A1+b2") == vec![(0, 0), (1, 1)],
            "names are unique after uppercasing",
        );
        expect(
            shift_formula_references("=A1+B1", 0, 0) == "=A1+B1",
            "a zero move keeps the formula",
        );
        expect(
            shift_formula_references("=A1+B1", 1, 1) == "=B2+C2",
            "a copy shifts every name",
        );
        expect(
            shift_formula_references("=a1+A1", 1, 0) == "=a1+A2",
            "a lowercase name stays put",
        );
        expect(
            shift_formula_references("=A1", -1, 0).is_empty(),
            "leaving the sheet clears the formula",
        );
        expect(
            shift_formula_references_at_or_after("=A1+C3", 2, 2, 1, 1) == "=A1+D4",
            "an insert shifts names at or after that line",
        );
        expect(
            shift_formula_references_in_region("=A1+B2", 0, 0, 0, 0, 1, 1) == "=B2+B2",
            "only a name inside the copied block moves",
        );
        expect(
            shift_formula_references_in_region("=A1", 0, 0, 0, 0, -1, 0).is_empty(),
            "a copied name above the sheet clears the formula",
        );
        expect(
            shift_formula_references_for_row_delete("=A1+A2+A3", 1, 1) == "=A1+#REF!+A2",
            "a deleted row breaks that name and pulls later rows up",
        );
        expect(
            shift_formula_references_for_column_delete("=A1+B1+C1", 1, 1) == "=A1+#REF!+B1",
            "a deleted column breaks that name and pulls later columns left",
        );
        expect(
            shift_formula_references_for_row_delete("=A1+A3", 0, 1) == "=#REF!+A1",
            "a cut of two rows pulls the next name back by two",
        );
        expect(
            shift_formula_references_for_row_delete("=A1", 2, 1) == "=A1",
            "a backwards cut changes nothing",
        );
        expect(
            shift_formula_references("=A1+1", 0, 1) == "=B1+1",
            "a bare number is not a cell name",
        );
    }
}
