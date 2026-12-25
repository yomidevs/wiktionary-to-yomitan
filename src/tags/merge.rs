use crate::Map;

use crate::models::kaikki::Tag;
use crate::tags::TAG_SEP;

/// Define the merge categories with their tag words.
///
/// Registering the words once via the macro gives both the list the merges use, and the
/// [`tag_category`] match, so the two cannot drift apart.
macro_rules! categories {
    ($($variant:ident => [$($word:literal),+ $(,)?],)+) => {
        /// The categories we merge tags by.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Category {
            $($variant,)+
        }

        impl Category {
            /// In merge order.
            const ALL: [Self; [$(Self::$variant,)+].len()] = [$(Self::$variant,)+];

            /// Its tag words, in the order they are merged in.
            const fn tags(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($word,)+],)+
                }
            }
        }

        /// The category of a tag word, if any.
        fn tag_category(word: &str) -> Option<Category> {
            match word {
                $($($word)|+ => Some(Category::$variant),)+
                _ => None,
            }
        }
    };
}

// Everything but the person tags is a subset of tag_order.json.
// TODO: At some point, generate those from that file
categories! {
    Person => ["first-person", "second-person", "third-person"],
    Case => [
        "nominative",
        "genitive",
        "dative",
        "accusative",
        "vocative",
        "ablative",
        "locative",
        "partitive",
    ],
    Voice => ["active", "passive"],
    Aspect => ["imperfective", "perfective"],
    Mood => ["imperative", "subjunctive", "indicative", "hortative", "interrogative"],
    NonFinite => ["gerund", "participle"],
    // [ko-en]
    Definitiveness => ["definite", "indefinite"],
    Gender => ["masculine", "feminine", "neuter"],
    GermanVerbType => ["weak", "strong", "mixed"],
}

impl Category {
    /// Join tags of this category: first-person, third-person > "first/third-person"
    fn join(self, tags: &[&str]) -> String {
        let word = tags.join(TAG_SEP);
        match self {
            Self::Person => word.replace("-person/", "/"),
            _ => word,
        }
    }

    /// The inverse of [`Self::join`]. `None` if the word is not made of tags of this category.
    fn split(self, word: &str) -> Option<Vec<&'static str>> {
        let find = |part: &str| self.tags().iter().copied().find(|tag| *tag == part);

        // Most words are not merged: skip the allocations below
        if !word.contains(TAG_SEP) {
            return find(word).map(|tag| vec![tag]);
        }

        let word = match self {
            Self::Person => word.replace('/', "-person/"),
            _ => word.to_string(),
        };
        word.split(TAG_SEP).map(find).collect()
    }

    /// Merge tags that only differ in the words of this category.
    ///
    /// Word order is not preserved, so this should be called before `sort_tags`.
    ///
    /// INVARIANT: if there are no duplicates in `tags` (ignoring word order), there are none after.
    fn merge(self, tags: &mut Vec<Tag>) {
        let mut merged = Vec::with_capacity(tags.len());

        // EXAMPLE: self is Case and tags are
        // ["nominative singular feminine", "accusative feminine singular"]
        //
        // Sorted shared words > tags of this category
        // ["feminine", "singular"] > ["nominative", "accusative"]
        let mut groups: Map<Vec<&str>, Vec<&str>> = Map::default();

        for tag in &*tags {
            // found: ["nominative"], shared: ["singular", "feminine"]
            let (mut found, mut shared) = (Vec::new(), Vec::new());
            for word in tag.split(' ') {
                match self.split(word) {
                    Some(parts) => found.extend(parts),
                    None => shared.push(word),
                }
            }

            if found.is_empty() {
                merged.push(tag.clone());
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
            let word = self.join(&found);
            shared.push(&word);
            merged.push(shared.join(" "));
        }

        *tags = merged;
    }
}

/// Apply every category merge.
///
/// Most forms have no category word at all, so classify the words once and skip the merges that
/// cannot match. Note that some merges are only relevant for certain editions, but they are
/// cheap enough not to gate on (Edition, Lang) pairs.
pub fn merge_tags_by_categories(tags: &mut Vec<Tag>) {
    let mut present = [false; Category::ALL.len()];
    for tag in &*tags {
        for word in tag.split(' ') {
            if let Some(category) = tag_category(word) {
                present[category as usize] = true;
            }
        }
    }

    for category in Category::ALL {
        if present[category as usize] {
            category.merge(tags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string_vec(str_vec: &[&str]) -> Vec<String> {
        str_vec.iter().map(|s| (*s).to_string()).collect()
    }

    fn make_test_merge_person_tags(received: &[&str], expected: &[&str]) {
        let mut vreceived: Vec<String> = to_string_vec(received);
        let vexpected: Vec<String> = to_string_vec(expected);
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
        let mut received = to_string_vec(&[
            "strong plural nominative/accusative",
            "strong plural nominative",
            "strong plural accusative",
        ]);
        merge_tags_by_categories(&mut received);
        assert_eq!(received, ["nominative/accusative plural strong"]);
    }

    #[test]
    fn merge_joins_words_of_the_same_row() {
        let mut received = to_string_vec(&["dative genitive plural"]);
        merge_tags_by_categories(&mut received);
        assert_eq!(received, ["plural genitive/dative"]);
    }

    #[test]
    fn merge_does_not_repeat_rows() {
        let mut received = to_string_vec(&[
            "plural nominative/accusative",
            "plural nominative",
            "plural accusative",
        ]);
        merge_tags_by_categories(&mut received);
        assert_eq!(received, ["plural nominative/accusative"]);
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
