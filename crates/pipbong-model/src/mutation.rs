use std::collections::BTreeSet;

use crate::Project;

pub struct FeatureGroupMutation;

impl FeatureGroupMutation {
    pub fn sorted_unique_indices(indices: &[usize]) -> Vec<usize> {
        let mut sorted = indices.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        sorted
    }

    fn index_blocked(project: &Project, index: usize, skip_feature_ids: &BTreeSet<&str>) -> bool {
        if skip_feature_ids.is_empty() {
            return false;
        }
        project
            .feature_at(index)
            .is_some_and(|feature| skip_feature_ids.contains(feature.id()))
    }

    pub fn indices_in_group(project: &Project, group_id: &str) -> Vec<usize> {
        if group_id.is_empty() {
            return Vec::new();
        }
        (0..project.feature_count())
            .filter(|index| {
                project
                    .feature_at(*index)
                    .is_some_and(|feature| feature.group_id() == group_id)
            })
            .collect()
    }

    pub fn is_group_contiguous(project: &Project, group_id: &str) -> bool {
        let indices = Self::indices_in_group(project, group_id);
        if indices.len() <= 1 {
            return true;
        }
        let mut sorted = indices;
        sorted.sort_unstable();
        sorted.windows(2).all(|pair| pair[1] == pair[0] + 1)
    }

    pub fn consolidate_group(
        project: &mut Project,
        group_id: &str,
        skip_feature_ids: &BTreeSet<&str>,
    ) -> bool {
        if group_id.is_empty() {
            return false;
        }
        let indices = Self::indices_in_group(project, group_id);
        if indices.len() <= 1 {
            return false;
        }
        let movable: Vec<usize> = indices
            .into_iter()
            .filter(|index| !Self::index_blocked(project, *index, skip_feature_ids))
            .collect();
        if movable.len() <= 1 {
            return false;
        }
        if movable.last().unwrap() - movable.first().unwrap() + 1 == movable.len() {
            return false;
        }
        let front = movable[0];
        project.move_features(&movable, front);
        true
    }

    pub fn consolidate_all(project: &mut Project, skip_feature_ids: &BTreeSet<&str>) -> bool {
        let mut changed = false;
        for _ in 0..8 {
            let mut pass_changed = false;
            let group_ids: Vec<String> = project
                .feature_groups()
                .iter()
                .map(|group| group.id().to_string())
                .collect();
            for group_id in group_ids {
                if Self::consolidate_group(project, &group_id, skip_feature_ids) {
                    pass_changed = true;
                    changed = true;
                }
            }
            if !pass_changed {
                break;
            }
        }
        changed
    }

    pub fn prune_empty_groups(project: &mut Project) {
        let empty: Vec<String> = project
            .feature_groups()
            .iter()
            .filter(|group| Self::indices_in_group(project, group.id()).is_empty())
            .map(|group| group.id().to_string())
            .collect();
        for group_id in empty {
            project.remove_feature_group(&group_id);
        }
    }

    pub fn repair_orphan_group_ids(project: &mut Project) {
        let count = project.feature_count();
        for index in 0..count {
            let Some(group_id) = project
                .feature_at(index)
                .map(|feature| feature.group_id().to_string())
            else {
                continue;
            };
            if group_id.is_empty() {
                continue;
            }
            if project.feature_group_by_id(&group_id).is_none() {
                if let Some(feature) = project.feature_at_mut(index) {
                    feature.set_group_id("");
                }
            }
        }
    }

    pub fn repair_on_load(project: &mut Project) -> bool {
        Self::repair_orphan_group_ids(project);
        let changed = Self::consolidate_all(project, &BTreeSet::new());
        Self::prune_empty_groups(project);
        changed
    }

    pub fn assign_to_group(project: &mut Project, group_id: &str, indices: &[usize]) -> bool {
        if group_id.is_empty()
            || indices.is_empty()
            || project.feature_group_by_id(group_id).is_none()
        {
            return false;
        }
        for index in Self::sorted_unique_indices(indices) {
            let Some(feature) = project.feature_at_mut(index) else {
                return false;
            };
            feature.set_group_id(group_id);
        }
        Self::consolidate_group(project, group_id, &BTreeSet::new());
        Self::prune_empty_groups(project);
        true
    }

    pub fn remove_from_group(project: &mut Project, indices: &[usize]) -> bool {
        let sorted = Self::sorted_unique_indices(indices);
        if sorted.is_empty() {
            return false;
        }
        let mut touched = BTreeSet::new();
        for index in sorted {
            let Some(feature) = project.feature_at_mut(index) else {
                continue;
            };
            if feature.group_id().is_empty() {
                continue;
            }
            touched.insert(feature.group_id().to_string());
            feature.set_group_id("");
        }
        for group_id in touched {
            Self::consolidate_group(project, &group_id, &BTreeSet::new());
        }
        Self::prune_empty_groups(project);
        true
    }

    pub fn create_group(project: &mut Project, name: &str, member_indices: &[usize]) -> String {
        let id = project.add_feature_group(name).id().to_string();
        if !member_indices.is_empty() {
            Self::assign_to_group(project, &id, member_indices);
        }
        id
    }

    pub fn delete_group(project: &mut Project, group_id: &str) -> bool {
        if group_id.is_empty() || project.feature_group_by_id(group_id).is_none() {
            return false;
        }
        project.remove_feature_group(group_id);
        Self::prune_empty_groups(project);
        true
    }

    pub fn rename_group(project: &mut Project, group_id: &str, new_name: &str) -> bool {
        if new_name.is_empty() {
            return false;
        }
        let Some(group) = project.feature_group_by_id_mut(group_id) else {
            return false;
        };
        group.set_name(new_name);
        true
    }

    pub fn after_features_reordered(
        project: &mut Project,
        moved_feature_ids: &[String],
        skip_feature_ids: &BTreeSet<&str>,
    ) {
        if moved_feature_ids.is_empty() {
            return;
        }
        let mut indices = Vec::new();
        let mut touched = BTreeSet::new();
        for id in moved_feature_ids {
            let Some(index) = (0..project.feature_count()).find(|index| {
                project
                    .feature_at(*index)
                    .is_some_and(|feature| feature.id() == id)
            }) else {
                continue;
            };
            indices.push(index);
            if let Some(group_id) = project
                .feature_at(index)
                .map(|feature| feature.group_id().to_string())
            {
                if !group_id.is_empty() {
                    touched.insert(group_id);
                }
            }
        }
        if indices.is_empty() {
            return;
        }
        Self::clear_isolated_membership(project, &indices);
        for group_id in touched {
            Self::consolidate_group(project, &group_id, skip_feature_ids);
        }
    }

    fn clear_isolated_membership(project: &mut Project, indices: &[usize]) {
        for index in indices {
            let Some(group_id) = project
                .feature_at(*index)
                .map(|feature| feature.group_id().to_string())
            else {
                continue;
            };
            if group_id.is_empty() {
                continue;
            }
            let prev_same = index
                .checked_sub(1)
                .and_then(|prev| project.feature_at(prev))
                .is_some_and(|feature| feature.group_id() == group_id);
            let next_same = project
                .feature_at(index + 1)
                .is_some_and(|feature| feature.group_id() == group_id);
            if !prev_same && !next_same {
                if let Some(feature) = project.feature_at_mut(*index) {
                    feature.set_group_id("");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(project: &Project) -> Vec<String> {
        (0..project.feature_count())
            .map(|index| project.feature_at(index).unwrap().id().to_string())
            .collect()
    }

    #[test]
    fn assign_consolidates_nonadjacent_members() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        project.add_feature_with_id("B", "B");
        project.add_feature_with_id("C", "C");
        let group_id = FeatureGroupMutation::create_group(&mut project, "G", &[0, 2]);
        assert!(!group_id.is_empty());
        assert!(FeatureGroupMutation::is_group_contiguous(
            &project, &group_id
        ));
        let members = FeatureGroupMutation::indices_in_group(&project, &group_id);
        assert_eq!(members.len(), 2);
        assert_eq!(project.feature_at(members[0]).unwrap().id(), "A");
        assert_eq!(project.feature_at(members[1]).unwrap().id(), "C");
    }

    #[test]
    fn repair_on_load_makes_members_contiguous() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        project.add_feature_with_id("X", "X");
        project.add_feature_with_id("B", "B");
        let group_id = project.add_feature_group("G").id().to_string();
        project.feature_at_mut(0).unwrap().set_group_id(&group_id);
        project.feature_at_mut(2).unwrap().set_group_id(&group_id);
        assert!(!FeatureGroupMutation::is_group_contiguous(
            &project, &group_id
        ));
        assert!(FeatureGroupMutation::repair_on_load(&mut project));
        assert!(FeatureGroupMutation::is_group_contiguous(
            &project, &group_id
        ));
    }

    #[test]
    fn orphan_group_id_is_cleared() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        project.feature_at_mut(0).unwrap().set_group_id("orphan-id");
        FeatureGroupMutation::repair_orphan_group_ids(&mut project);
        assert!(project.feature_at(0).unwrap().group_id().is_empty());
    }

    #[test]
    fn partial_consolidate_keeps_skipped_member_with_the_group() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        project.add_feature_with_id("B", "B");
        project.add_feature_with_id("X", "X");
        project.add_feature_with_id("C", "C");
        let group_id = project.add_feature_group("G").id().to_string();
        for index in [0usize, 1, 3] {
            project
                .feature_at_mut(index)
                .unwrap()
                .set_group_id(&group_id);
        }
        let skipped = project.feature_at(1).unwrap().id().to_string();
        let mut skip = BTreeSet::new();
        skip.insert(skipped.as_str());
        assert!(FeatureGroupMutation::consolidate_group(
            &mut project,
            &group_id,
            &skip
        ));
        assert!(FeatureGroupMutation::is_group_contiguous(
            &project, &group_id
        ));
    }

    #[test]
    fn reorder_by_id_keeps_the_group_contiguous() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        project.add_feature_with_id("B", "B");
        project.add_feature_with_id("C", "C");
        let group_id = FeatureGroupMutation::create_group(&mut project, "G", &[0, 2]);
        let moved_id = project.feature_at(1).unwrap().id().to_string();
        project.move_feature(1, 2);
        FeatureGroupMutation::after_features_reordered(&mut project, &[moved_id], &BTreeSet::new());
        assert!(FeatureGroupMutation::is_group_contiguous(
            &project, &group_id
        ));
        assert_eq!(ids(&project).len(), 3);
    }

    #[test]
    fn assign_stops_on_a_missing_index_after_earlier_writes() {
        let mut project = Project::new();
        project.add_feature_with_id("A", "A");
        let group_id = project.add_feature_group("G").id().to_string();
        assert!(!FeatureGroupMutation::assign_to_group(
            &mut project,
            &group_id,
            &[0, 4]
        ));
        assert_eq!(project.feature_at(0).unwrap().group_id(), group_id);
    }

    #[test]
    fn move_feature_matches_std_rotate() {
        let mut project = Project::new();
        for name in ["A", "B", "C", "D"] {
            project.add_feature_with_id(name, name);
        }
        project.move_feature(0, 2);
        assert_eq!(ids(&project), vec!["B", "C", "A", "D"]);
        project.move_feature(3, 1);
        assert_eq!(ids(&project), vec!["B", "D", "C", "A"]);
    }
}
