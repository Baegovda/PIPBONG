//! Choosing a window while the user points at the screen.
//!
//! The hook still lives in the existing program. This step only decides which
//! supplied window can be chosen, and which pointer or key ends the pick.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickWindow {
    pub root: u64,
    pub visible: bool,
    pub iconic: bool,
    pub own_process: bool,
    pub process_id: u64,
    pub title: String,
    pub class_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickInput {
    Move,
    LeftButton,
    RightButton,
    Escape,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickStep {
    Hover(u64),
    ClearHover,
    Accept {
        hwnd: u64,
        process_id: u64,
        title: String,
    },
    Cancel,
    Pass,
}

fn display_title(window: &PickWindow) -> String {
    if window.title.is_empty() {
        window.class_name.clone()
    } else {
        window.title.clone()
    }
}

fn is_pickable(window: &PickWindow) -> bool {
    window.root != 0 && window.visible && !window.iconic && !window.own_process
}

pub fn pick_step(window: Option<&PickWindow>, input: PickInput) -> PickStep {
    let chosen = window.filter(|window| is_pickable(window));
    match input {
        PickInput::Move => match chosen {
            Some(window) => PickStep::Hover(window.root),
            None => PickStep::ClearHover,
        },
        PickInput::LeftButton => match chosen {
            Some(window) => PickStep::Accept {
                hwnd: window.root,
                process_id: window.process_id,
                title: display_title(window),
            },
            None => PickStep::Cancel,
        },
        PickInput::RightButton | PickInput::Escape => PickStep::Cancel,
        PickInput::Other => PickStep::Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::{pick_step, PickInput, PickStep, PickWindow};

    fn foreign(title: &str, class_name: &str) -> PickWindow {
        PickWindow {
            root: 42,
            visible: true,
            iconic: false,
            own_process: false,
            process_id: 7,
            title: title.to_string(),
            class_name: class_name.to_string(),
        }
    }

    #[test]
    fn window_pick_accepts_a_visible_foreign_window() {
        let named = foreign("게임", "GameClass");
        assert_eq!(
            pick_step(Some(&named), PickInput::Move),
            PickStep::Hover(42)
        );
        assert_eq!(
            pick_step(Some(&named), PickInput::LeftButton),
            PickStep::Accept {
                hwnd: 42,
                process_id: 7,
                title: "게임".to_string(),
            }
        );
        assert_eq!(
            pick_step(Some(&named), PickInput::RightButton),
            PickStep::Cancel
        );
        assert_eq!(pick_step(Some(&named), PickInput::Escape), PickStep::Cancel);
        assert_eq!(pick_step(Some(&named), PickInput::Other), PickStep::Pass);

        let untitled = foreign("", "GameClass");
        assert_eq!(
            pick_step(Some(&untitled), PickInput::LeftButton),
            PickStep::Accept {
                hwnd: 42,
                process_id: 7,
                title: "GameClass".to_string(),
            }
        );

        let mut own = foreign("우리", "App");
        own.own_process = true;
        let mut iconic = foreign("접힘", "App");
        iconic.iconic = true;
        let mut hidden = foreign("숨김", "App");
        hidden.visible = false;
        let mut missing = foreign("없음", "App");
        missing.root = 0;
        for window in [own, iconic, hidden, missing] {
            assert_eq!(
                pick_step(Some(&window), PickInput::LeftButton),
                PickStep::Cancel
            );
            assert_eq!(
                pick_step(Some(&window), PickInput::Move),
                PickStep::ClearHover
            );
        }
        assert_eq!(pick_step(None, PickInput::LeftButton), PickStep::Cancel);
        assert_eq!(pick_step(None, PickInput::Move), PickStep::ClearHover);
        assert_eq!(pick_step(None, PickInput::Escape), PickStep::Cancel);
    }
}
