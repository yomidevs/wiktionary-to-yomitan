//! Preprocesses the tags of an entry, its forms and its senses.

use crate::{
    lang::{Edition, Lang},
    models::kaikki::{Tag, WordEntry},
    tags::general_tag,
};

pub fn preprocess_tags(edition: Edition, source: Lang, entry: &mut WordEntry) {
    if edition == Edition::En {
        remove_general_tags(entry);
    }

    match (edition, source) {
        (Edition::Ja, Lang::Ja) => preprocess_tags_ja_ja(entry),
        (Edition::En, Lang::De) => preprocess_tags_de_en(entry),
        (Edition::El, _) => preprocess_tags_el(entry),
        _ => (),
    }
}

/// The English edition gives both the general and the precise tag of some table headers:
/// ["subjunctive", "subjunctive-ii"] -> ["subjunctive-ii"]
fn remove_general_tags(entry: &mut WordEntry) {
    for form in &mut entry.forms {
        let general: Vec<_> = form
            .tags
            .iter()
            .filter_map(|tag| general_tag(tag))
            .collect();
        form.tags.retain(|tag| !general.contains(&tag.as_str()));
    }
}

/// Remove the tags that only the tables have, to merge their rows with the definitions.
fn preprocess_tags_de_en(entry: &mut WordEntry) {
    let is_noun = matches!(entry.pos.as_str(), "noun" | "name");

    for form in &mut entry.forms {
        let tags = &mut form.tags;
        let has = |tags: &[Tag], tag: &str| tags.iter().any(|t| t == tag);

        // Without article, the inflection is always strong
        // https://en.wikipedia.org/wiki/German_adjectives#Strong_inflection
        if has(tags, "strong") {
            tags.retain(|tag| tag != "without-article");
        }

        // Redundant: the subjunctive is "subjunctive-i/ii", never "present" or "preterite"
        if has(tags, "present") || has(tags, "preterite") {
            tags.retain(|tag| tag != "indicative");
        }

        // Only means that the table shows the article: die Häuser
        if is_noun && has(tags, "plural") {
            tags.retain(|tag| tag != "definite");
        }

        // Predicative adjectives do not decline
        // NOTE: removing every complete category (all genders etc.) was tried instead, but it
        // depends on the language and the merge order. Outside of German, it only shortens rows.
        if has(tags, "predicative") {
            tags.retain(|tag| {
                !matches!(
                    tag.as_str(),
                    "masculine" | "feminine" | "neuter" | "singular" | "plural"
                )
            });
        }
    }
}

fn preprocess_tags_el(entry: &mut WordEntry) {
    // Fetch gender from a matching form
    let gender_tags = ["masculine", "feminine", "neuter"];
    for form in &entry.forms {
        if form.form == entry.word {
            for sense in &mut entry.senses {
                for tag in &form.tags {
                    if gender_tags.contains(&tag.as_str()) && !sense.tags.contains(tag) {
                        sense.tags.push(tag.into());
                    }
                }
            }
        }
    }
}

fn preprocess_tags_ja_ja(entry: &mut WordEntry) {
    let forms = entry.forms.iter_mut().map(|form| &mut form.tags);
    let senses = entry.senses.iter_mut().map(|sense| &mut sense.tags);
    for tags in std::iter::once(&mut entry.tags).chain(forms).chain(senses) {
        // This should probably have been done in wiktextract: suru verbs come as irregular + sa-row
        if tags.iter().any(|tag| tag == "sa-row") {
            for tag in tags.iter_mut().filter(|tag| *tag == "irregular") {
                *tag = "suru".to_string();
            }
        }
        tags.retain(|tag| !tag.ends_with("-row"));
        if tags.iter().any(|tag| tag == "ichidan") {
            tags.retain(|tag| tag != "shimoichidan" && tag != "kamiichidan");
        }
    }
}
