use crate::Map;

use crate::models::kaikki::{Tag, TagRow};
use crate::tags::TAG_SEP;
use crate::tags::tags_constants::{Category, tag_category};

impl Category {
    /// Join tags of this category into a merged tag: first-person, third-person > first/third-person
    fn join(self, tags: &[&str]) -> Tag {
        let merged = tags.join(TAG_SEP);
        match self {
            Self::Person => merged.replace("-person/", "/"),
            _ => merged,
        }
    }

    /// Split a merged tag. `None` if it has a tag that is not of this category.
    fn split(self, merged: &str) -> Option<Vec<&'static str>> {
        let find = |tag: &str| self.tags().iter().copied().find(|t| *t == tag);

        // Most tags are not merged: skip the allocations below
        if !merged.contains(TAG_SEP) {
            return find(merged).map(|tag| vec![tag]);
        }

        let merged = match self {
            Self::Person => merged.replace('/', "-person/"),
            _ => merged.to_string(),
        };
        merged.split(TAG_SEP).map(find).collect()
    }

    /// Merge rows that only differ in the tags of this category.
    ///
    /// Tag order is not preserved, so this should be called before `sort_tags`.
    ///
    /// INVARIANT: if there are no duplicates in `rows` (ignoring tag order), there are none after.
    fn merge(self, rows: &mut Vec<TagRow>) {
        let mut merged = Vec::with_capacity(rows.len());

        // EXAMPLE: self is Case and rows are
        // ["nominative singular feminine", "accusative feminine singular"]
        //
        // Sorted shared tags > tags of this category
        // ["feminine", "singular"] > ["nominative", "accusative"]
        let mut groups: Map<Vec<&str>, Vec<&str>> = Map::default();

        for row in &*rows {
            // found: ["nominative"], shared: ["singular", "feminine"]
            let (mut found, mut shared) = (Vec::new(), Vec::new());
            for tag in row.tags() {
                match self.split(tag) {
                    Some(parts) => found.extend(parts),
                    None => shared.push(tag),
                }
            }

            if found.is_empty() {
                merged.push(row.clone());
            } else {
                shared.sort_unstable();
                groups.entry(shared).or_default().extend(found);
            }
        }

        for (mut shared, mut found) in groups {
            // Same order as self.tags(), without duplicates
            found.sort_by_key(|tag| self.tags().iter().position(|t| t == tag));
            found.dedup();

            // ["nominative", "accusative"] > "feminine singular nominative/accusative"
            let tag = self.join(&found);
            shared.push(&tag);
            merged.push(TagRow::from_tags(&shared));
        }

        *rows = merged;
    }
}

/// Apply every category merge.
///
/// Most forms have nothing to merge, so count the tags once and skip the categories with fewer
/// than two. Note that some merges are only relevant for certain editions, but they are
/// cheap enough not to gate on (Edition, Lang) pairs.
pub fn merge_tag_rows(rows: &mut Vec<TagRow>) {
    let mut count = [0; Category::ALL.len()];
    for row in &*rows {
        // Performance: a single split is faster than row.tags() and then splitting each tag
        for tag in row.as_str().split([' ', '/']) {
            if let Some(category) = tag_category(tag) {
                count[category as usize] += 1;
            }
        }
    }

    for category in Category::ALL {
        if count[category as usize] > 1 {
            category.merge(rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::kaikki::to_tag_rows;

    fn make_test_merge_person_tags(received: &[&str], expected: &[&str]) {
        let mut vreceived = to_tag_rows(received);
        let vexpected = to_tag_rows(expected);
        Category::Person.merge(&mut vreceived);
        assert_eq!(vreceived, vexpected);
    }

    #[test]
    fn merge_person_tags1() {
        make_test_merge_person_tags(
            &[
                "first-person singular present",
                "third-person singular present",
            ],
            &["present singular first/third-person"],
        );
    }

    #[test]
    fn merge_does_not_repeat_tags() {
        let mut received = to_tag_rows(&[
            "strong plural nominative/accusative",
            "strong plural nominative",
            "strong plural accusative",
        ]);
        merge_tag_rows(&mut received);
        assert_eq!(
            received,
            to_tag_rows(&["nominative/accusative plural strong"])
        );
    }

    #[test]
    fn merge_joins_tags_of_the_same_row() {
        let mut received = to_tag_rows(&["dative genitive plural"]);
        merge_tag_rows(&mut received);
        assert_eq!(received, to_tag_rows(&["plural genitive/dative"]));
    }

    #[test]
    fn merge_does_not_repeat_rows() {
        let mut received = to_tag_rows(&[
            "plural nominative/accusative",
            "plural nominative",
            "plural accusative",
        ]);
        merge_tag_rows(&mut received);
        assert_eq!(received, to_tag_rows(&["nominative/accusative plural"]));
    }

    // Improvement over the original that would return:
    // "first/second-person singular past",
    // "third-person singular past",
    #[test]
    fn merge_person_tags2() {
        make_test_merge_person_tags(
            &[
                "first-person singular past",
                "second-person singular past",
                "third-person singular past",
            ],
            &["past singular first/second/third-person"],
        );
    }
}
