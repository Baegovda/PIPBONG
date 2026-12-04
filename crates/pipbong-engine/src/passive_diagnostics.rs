/// Whether an error window may open. Matches `CrashReporter::interactiveReportsAllowed`.
///
/// A nonempty `PIPBONG_DATA_DIR` together with `PIPBONG_SMOKE_TEST=1` or
/// `PIPBONG_SELF_TEST_UI=1` hides that window. Either condition alone does not.
pub fn interactive_reports_allowed_from(
    data_dir: Option<&str>,
    smoke: Option<&str>,
    self_test_ui: Option<&str>,
) -> bool {
    let isolated = data_dir.is_some_and(|value| !value.is_empty());
    let inspection = env_int(smoke) == 1 || env_int(self_test_ui) == 1;
    !(isolated && inspection)
}

/// Reads the same three variables the Windows app reads.
pub fn interactive_reports_allowed() -> bool {
    interactive_reports_allowed_from(
        std::env::var("PIPBONG_DATA_DIR").ok().as_deref(),
        std::env::var("PIPBONG_SMOKE_TEST").ok().as_deref(),
        std::env::var("PIPBONG_SELF_TEST_UI").ok().as_deref(),
    )
}

fn env_int(value: Option<&str>) -> i32 {
    let Some(raw) = value else {
        return 0;
    };
    let text = raw.trim();
    if text.is_empty() {
        return 0;
    }
    text.parse::<i32>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{interactive_reports_allowed, interactive_reports_allowed_from};

    fn check(condition: bool, message: &str) -> bool {
        if condition {
            return true;
        }
        eprintln!("Passive diagnostics FAILED: {message}");
        false
    }

    #[test]
    fn isolated_inspection_hides_the_error_window() {
        assert!(run());
    }

    fn run() -> bool {
        if !check(
            interactive_reports_allowed_from(None, Some("1"), Some("0")),
            "flag alone cannot suppress ordinary diagnostics",
        ) {
            return false;
        }
        if !check(
            !interactive_reports_allowed_from(
                Some("isolated-diagnostic-fixture"),
                Some("1"),
                Some("0"),
            ),
            "isolated smoke inspection suppresses diagnostic UI",
        ) {
            return false;
        }
        if !check(
            !interactive_reports_allowed_from(
                Some("isolated-diagnostic-fixture"),
                Some("0"),
                Some("1"),
            ),
            "isolated offscreen check suppresses diagnostic UI",
        ) {
            return false;
        }
        if !check(
            interactive_reports_allowed_from(
                Some("isolated-diagnostic-fixture"),
                Some("0"),
                Some("0"),
            ),
            "custom data directory alone retains ordinary diagnostics",
        ) {
            return false;
        }
        if !check(
            interactive_reports_allowed_from(Some(""), Some("1"), Some("1")),
            "empty data directory is not an isolated inspection",
        ) {
            return false;
        }
        if !check(
            interactive_reports_allowed_from(
                Some("isolated-diagnostic-fixture"),
                Some("2"),
                Some("no"),
            ),
            "only the integer 1 counts as an inspection flag",
        ) {
            return false;
        }
        if !check(
            !interactive_reports_allowed_from(
                Some("isolated-diagnostic-fixture"),
                None,
                Some("01"),
            ),
            "a leading zero still counts as the integer 1",
        ) {
            return false;
        }
        let live = interactive_reports_allowed();
        let from_env = interactive_reports_allowed_from(
            std::env::var("PIPBONG_DATA_DIR").ok().as_deref(),
            std::env::var("PIPBONG_SMOKE_TEST").ok().as_deref(),
            std::env::var("PIPBONG_SELF_TEST_UI").ok().as_deref(),
        );
        check(live == from_env, "process environment uses the same rule")
    }
}
