//! Value-only profile list. Icons and selection stay here; the widget does not.

#[derive(Clone, Debug)]
pub struct ProfileRow {
    pub id: String,
    pub name: String,
    pub target_title: String,
    pub process_path: String,
    pub cached_icon: Option<String>,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct WindowMark {
    pub title: String,
    pub process_path: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug)]
struct Shown {
    id: String,
    name: String,
    tooltip: String,
    icon: String,
    draggable: bool,
}

#[derive(Debug)]
pub struct ProfileList {
    items: Vec<Shown>,
    current: i32,
    scroll: i32,
    delete_enabled: bool,
    signals: u32,
}

impl Default for ProfileList {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            current: -1,
            scroll: 0,
            delete_enabled: false,
            signals: 0,
        }
    }
}

impl ProfileList {
    pub fn signals(&self) -> u32 {
        self.signals
    }

    pub fn scroll(&self) -> i32 {
        self.scroll
    }

    pub fn set_scroll(&mut self, value: i32) {
        self.scroll = value;
    }

    pub fn delete_enabled(&self) -> bool {
        self.delete_enabled
    }

    pub fn current_row(&self) -> i32 {
        self.current
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn name_at(&self, row: usize) -> Option<&str> {
        self.items.get(row).map(|item| item.name.as_str())
    }

    pub fn icon_at(&self, row: usize) -> Option<&str> {
        self.items.get(row).map(|item| item.icon.as_str())
    }

    pub fn tooltip_at(&self, row: usize) -> Option<&str> {
        self.items.get(row).map(|item| item.tooltip.as_str())
    }

    pub fn draggable_at(&self, row: usize) -> bool {
        self.items.get(row).is_some_and(|item| item.draggable)
    }

    pub fn refresh(
        &mut self,
        rows: &[ProfileRow],
        active_id: &str,
        fallback: &str,
        mut process_icon: impl FnMut(&str) -> Option<String>,
        mut windows: impl FnMut() -> Vec<WindowMark>,
    ) {
        let previous = self.current_id().map(str::to_string);
        let same_selection = previous.as_deref() == Some(active_id);
        let scroll = self.scroll;
        let mut listed = Vec::new();
        let mut seen: Option<Vec<WindowMark>> = None;
        for row in rows {
            listed.push(show_row(
                row,
                fallback,
                &mut process_icon,
                &mut windows,
                &mut seen,
            ));
        }
        let mut active_row = -1;
        let mut can_delete = false;
        for (index, row) in rows.iter().enumerate() {
            if row.id == active_id {
                active_row = index as i32;
                can_delete = !row.is_default;
            }
        }
        self.items = listed;
        self.current = active_row;
        if same_selection {
            self.scroll = scroll;
        } else {
            self.scroll = 0;
        }
        self.delete_enabled = rows.len() > 1 && can_delete;
    }

    pub fn sync_selection(&mut self, active_id: &str) {
        self.current = self
            .items
            .iter()
            .position(|item| item.id == active_id)
            .map(|index| index as i32)
            .unwrap_or(-1);
    }

    fn current_id(&self) -> Option<&str> {
        usize::try_from(self.current)
            .ok()
            .and_then(|index| self.items.get(index))
            .map(|item| item.id.as_str())
    }
}

fn show_row(
    row: &ProfileRow,
    fallback: &str,
    process_icon: &mut impl FnMut(&str) -> Option<String>,
    windows: &mut impl FnMut() -> Vec<WindowMark>,
    seen: &mut Option<Vec<WindowMark>>,
) -> Shown {
    let name = if row.is_default {
        "기본".to_string()
    } else {
        row.name.clone()
    };
    let detail = if row.is_default {
        "시스템 기본 프로필\n이름·순서 변경 불가 · 타겟 미지정 · 연결된 프로그램이 없을 때 자동 선택"
            .to_string()
    } else if row.target_title.is_empty() {
        "타겟 없음".to_string()
    } else {
        let process = file_name(&row.process_path.replace('\\', "/"));
        if process.is_empty() {
            format!("타겟: {}", row.target_title)
        } else {
            format!("타겟: {}\n프로세스: {process}", row.target_title)
        }
    };
    Shown {
        id: row.id.clone(),
        tooltip: format!("{name}\n{detail}"),
        icon: resolve_icon(row, fallback, process_icon, windows, seen),
        draggable: !row.is_default,
        name,
    }
}

fn resolve_icon(
    row: &ProfileRow,
    fallback: &str,
    process_icon: &mut impl FnMut(&str) -> Option<String>,
    windows: &mut impl FnMut() -> Vec<WindowMark>,
    seen: &mut Option<Vec<WindowMark>>,
) -> String {
    if row.is_default {
        return fallback.to_string();
    }
    if let Some(icon) = &row.cached_icon {
        return icon.clone();
    }
    if !row.process_path.is_empty() {
        if let Some(icon) = process_icon(&row.process_path) {
            return icon;
        }
    }
    if row.target_title.is_empty() {
        return fallback.to_string();
    }
    if seen.is_none() {
        *seen = Some(windows());
    }
    let expected = identity(&row.process_path);
    let mut candidate = String::new();
    let mut candidate_path = String::new();
    for window in seen.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        if !window
            .title
            .to_lowercase()
            .contains(&row.target_title.to_lowercase())
        {
            continue;
        }
        let path = identity(&window.process_path);
        if path.is_empty() || (!expected.is_empty() && path != expected) {
            continue;
        }
        if !candidate_path.is_empty() && candidate_path != path {
            return fallback.to_string();
        }
        candidate_path = path;
        if let Some(icon) = &window.icon {
            candidate = icon.clone();
        }
    }
    if candidate.is_empty() {
        fallback.to_string()
    } else {
        candidate
    }
}

fn identity(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        clean_path(&path.replace('\\', "/")).to_lowercase()
    }
}

fn clean_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if parts.last().is_some_and(|kept: &&str| !kept.ends_with(':')) {
                parts.pop();
            }
            continue;
        }
        parts.push(part);
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn file_name(path: &str) -> String {
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{ProfileList, ProfileRow, WindowMark};

    fn row(
        id: &str,
        name: &str,
        title: &str,
        path: &str,
        cached: Option<&str>,
        is_default: bool,
    ) -> ProfileRow {
        ProfileRow {
            id: id.to_string(),
            name: name.to_string(),
            target_title: title.to_string(),
            process_path: path.to_string(),
            cached_icon: cached.map(str::to_string),
            is_default,
        }
    }

    #[test]
    fn profile_list_matches_the_scripted_checks() {
        let mut list = ProfileList::default();
        let mut enumerations = 0u32;
        let sample = || {
            vec![
                WindowMark {
                    title: "Shared game".to_string(),
                    process_path: "C:/wrong/game.exe".to_string(),
                    icon: Some("wrong".to_string()),
                },
                WindowMark {
                    title: "Shared game".to_string(),
                    process_path: "C:/owner/game.exe".to_string(),
                    icon: Some("expected".to_string()),
                },
                WindowMark {
                    title: "Unique tool".to_string(),
                    process_path: "C:/tool/app.exe".to_string(),
                    icon: Some("expected".to_string()),
                },
            ]
        };
        let mut rows = vec![
            row("default", "cannot rename", "", "", None, true),
            row(
                "known",
                "긴 프로필 이름을 끝까지 툴팁으로 읽을 수 있어요",
                "Shared",
                r"C:\OWNER\sub\..\game.exe",
                None,
                false,
            ),
            row(
                "missing",
                "Unavailable program",
                "Shared",
                "C:/missing/game.exe",
                None,
                false,
            ),
            row("ambiguous", "Ambiguous title", "Shared", "", None, false),
            row("unique", "Unique program", "Unique", "", None, false),
        ];
        list.refresh(
            &rows,
            "known",
            "fallback",
            |_| None,
            || {
                enumerations += 1;
                sample()
            },
        );
        assert_eq!(enumerations, 1, "Profile list FAILED: one window pass");
        assert_eq!(list.signals(), 0, "Profile list FAILED: rebuild publishes");
        assert_eq!(list.current_row(), 1, "Profile list FAILED: active row");
        assert!(
            list.delete_enabled(),
            "Profile list FAILED: delete stays off"
        );
        assert_eq!(list.name_at(0), Some("기본"));
        assert!(
            !list.draggable_at(0),
            "Profile list FAILED: default can move"
        );
        assert_eq!(list.icon_at(1), Some("expected"));
        assert_eq!(list.icon_at(2), Some("fallback"));
        assert_eq!(list.icon_at(3), Some("fallback"));
        assert_eq!(list.icon_at(4), Some("expected"));
        let tip = list.tooltip_at(1).unwrap_or("");
        assert!(
            tip.starts_with("긴 프로필 이름을 끝까지 툴팁으로 읽을 수 있어요\n")
                && tip.contains("game.exe"),
            "Profile list FAILED: tooltip"
        );
        list.refresh(
            &rows,
            "default",
            "fallback",
            |_| None,
            || {
                enumerations += 1;
                sample()
            },
        );
        assert!(
            !list.delete_enabled() && list.signals() == 0,
            "Profile list FAILED: default deletion guard"
        );
        list.sync_selection("unique");
        assert_eq!(list.current_row(), 4);
        assert_eq!(list.signals(), 0);
        list.sync_selection("deleted-profile");
        assert_eq!(list.current_row(), -1);
        assert_eq!(list.signals(), 0);
        for index in 0..30 {
            rows.push(row(&index.to_string(), "scroll row", "", "", None, false));
        }
        list.refresh(
            &rows,
            "unique",
            "fallback",
            |_| None,
            || {
                enumerations += 1;
                sample()
            },
        );
        list.set_scroll(40);
        list.refresh(
            &rows,
            "unique",
            "fallback",
            |_| None,
            || {
                enumerations += 1;
                sample()
            },
        );
        assert_eq!(list.scroll(), 40, "Profile list FAILED: scroll retention");
        assert_eq!(list.signals(), 0);
        for row in &mut rows {
            row.cached_icon = Some("fallback".to_string());
        }
        let before = enumerations;
        list.refresh(
            &rows,
            "unique",
            "fallback",
            |_| None,
            || {
                enumerations += 1;
                sample()
            },
        );
        assert_eq!(
            enumerations, before,
            "Profile list FAILED: cached list enumerates"
        );
    }
}
