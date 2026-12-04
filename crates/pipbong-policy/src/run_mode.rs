#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeatureRunMode {
    Hold,
    RepeatInfinite,
    #[default]
    RepeatCount,
    Trigger,
}

impl FeatureRunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hold => "Hold",
            Self::RepeatInfinite => "RepeatInfinite",
            Self::RepeatCount => "RepeatCount",
            Self::Trigger => "Trigger",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value {
            "Hold" => Self::Hold,
            "RepeatInfinite" => Self::RepeatInfinite,
            "Trigger" => Self::Trigger,
            _ => Self::RepeatCount,
        }
    }
}
