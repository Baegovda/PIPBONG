use crate::{Feature, FeatureGroup};

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    version: i64,
    target_window_title: String,
    project_directory: String,
    features: Vec<Feature>,
    groups: Vec<FeatureGroup>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            version: 1,
            target_window_title: String::new(),
            project_directory: String::new(),
            features: Vec::new(),
            groups: Vec::new(),
        }
    }
}

impl Project {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn version(&self) -> i64 {
        self.version
    }

    pub fn target_window_title(&self) -> &str {
        &self.target_window_title
    }

    pub fn set_target_window_title(&mut self, title: impl Into<String>) {
        self.target_window_title = title.into();
    }

    pub fn project_directory(&self) -> &str {
        &self.project_directory
    }

    pub fn set_project_directory(&mut self, directory: impl Into<String>) {
        self.project_directory = directory.into();
    }

    pub fn push_feature(&mut self, feature: Feature) {
        self.features.push(feature);
    }

    pub fn push_group(&mut self, group: FeatureGroup) {
        self.groups.push(group);
    }

    pub fn feature_count(&self) -> usize {
        self.features.len()
    }

    pub fn feature_at(&self, index: usize) -> Option<&Feature> {
        self.features.get(index)
    }

    pub fn feature_at_mut(&mut self, index: usize) -> Option<&mut Feature> {
        self.features.get_mut(index)
    }

    pub fn feature_by_id(&self, id: &str) -> Option<&Feature> {
        self.features.iter().find(|feature| feature.id() == id)
    }

    pub fn feature_by_id_mut(&mut self, id: &str) -> Option<&mut Feature> {
        self.features.iter_mut().find(|feature| feature.id() == id)
    }

    pub fn add_feature(&mut self, name: impl Into<String>) -> usize {
        self.features.push(Feature::new(name));
        self.features.len() - 1
    }

    pub fn add_feature_with_id(&mut self, id: impl Into<String>, name: impl Into<String>) -> usize {
        self.features.push(Feature::with_id(id, name));
        self.features.len() - 1
    }

    /// `from < to` slides the item toward the higher index. Otherwise the item lands at `to`.
    pub fn move_feature(&mut self, from: usize, to: usize) {
        if from >= self.features.len() || to >= self.features.len() || from == to {
            return;
        }
        if from < to {
            self.features[from..=to].rotate_left(1);
        } else {
            self.features[to..=from].rotate_right(1);
        }
    }

    /// Moves a strictly increasing index block to `insert_index`. Invalid input changes nothing.
    pub fn move_features(&mut self, indices: &[usize], mut insert_index: usize) {
        if indices.is_empty() {
            return;
        }
        let mut sorted = indices.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return;
        }
        if sorted.iter().any(|index| *index >= self.features.len()) {
            return;
        }
        let moved: Vec<Feature> = sorted
            .iter()
            .map(|index| self.features[*index].clone())
            .collect();
        for index in sorted.iter().rev() {
            self.features.remove(*index);
        }
        for index in &sorted {
            if *index < insert_index {
                insert_index -= 1;
            }
        }
        if insert_index > self.features.len() {
            insert_index = self.features.len();
        }
        for (offset, feature) in moved.into_iter().enumerate() {
            self.features.insert(insert_index + offset, feature);
        }
    }

    pub fn feature_groups(&self) -> &[FeatureGroup] {
        &self.groups
    }

    pub fn feature_group_by_id(&self, id: &str) -> Option<&FeatureGroup> {
        self.groups.iter().find(|group| group.id() == id)
    }

    pub fn feature_group_by_id_mut(&mut self, id: &str) -> Option<&mut FeatureGroup> {
        self.groups.iter_mut().find(|group| group.id() == id)
    }

    pub fn add_feature_group(&mut self, name: impl Into<String>) -> &FeatureGroup {
        self.groups.push(FeatureGroup::new(name));
        self.groups.last().expect("group just inserted")
    }

    pub fn remove_feature_group(&mut self, id: &str) {
        self.groups.retain(|group| group.id() != id);
        self.clear_group_id_from_features(id);
    }

    pub fn clear_group_id_from_features(&mut self, group_id: &str) {
        for feature in &mut self.features {
            if feature.group_id() == group_id {
                feature.set_group_id("");
            }
        }
    }
}
