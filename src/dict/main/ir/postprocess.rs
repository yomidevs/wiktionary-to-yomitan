//! Post-processing pass.
//!
//! Deduplicates and normalizes tags across all forms.

use crate::{
    Map, Set,
    cli::LangSpecs,
    dict::main::ir::{FormMap, FormSource, LemmaMap, Tidy, found_ir_message_impl, page_title},
    lang::{Edition, Lang},
    models::kaikki::TagRow,
    tags::{merge_tag_rows, remove_redundant_tag_rows, sort_tag_rows, sort_tags},
    utils::{has_kanji, is_kana, is_kanji_c},
};

pub fn postprocess_main(langs: LangSpecs, irs: &mut Tidy) {
    // Check for form redirects A > B where B does not have a lemma, to remove bloat.
    // This can happen when:
    // 1. A form redirects to another form that's not registered as a lemma
    // 2. Data inconsistencies in the source dictionary
    //
    // Caveats:
    // 1. People using multiple dictionaries, where B as a lemma in another dict.
    // 2. A > B > C and C has a lemma (to test)
    // check_orphaned_redirects(irs);

    // SAFETY: for the main dictionary, EditionSpec is always of the One variant.
    // This cast is only for convenience, we could match on EditionSpec variants directly.
    let edition: Edition = langs.edition.try_into().unwrap();
    if (edition, langs.source) == (Edition::Ja, Lang::Ja) {
        let kana_to_kanji = collect_kana_to_kanji(&irs.form_map);
        postprocess_japanese_kanji_lemmas(irs, &kana_to_kanji);
        postprocess_japanese_kanji_forms(&mut irs.form_map, &kana_to_kanji);
        postprocess_japanese_odoriji_lemmas(irs);
        // Write ir message again after the changes.
        found_ir_message_impl(langs, irs);
    }

    // Comes after the rest in case some other postprocessing logic added redundant rows.
    postprocess_forms(&mut irs.form_map);

    // Comes last because sorting the tags would break the "« word" part.
    link_forms_to_lemma(langs.source, irs);
}

/// If a form redirects to a word that is not a lemma, but a form of one, redirect to that lemma.
///
/// Ex. καθορισμένη > καθορισμένος > καθορίζω becomes καθορισμένη > καθορίζω.
///
/// Those words have no lemma because we skip the entries that only describe another word
/// ("participle of..."). Without this, their forms show nothing: Yomitan only follows one redirect,
/// and the other formats drop the forms without a lemma.
///
/// The word is kept in the tags (feminine singular « καθορισμένος), written like Yomitan writes
/// several steps. Otherwise nejsem (I am not) > nebýt > být would look like "I am".
///
/// If the word is not a form of any lemma, the redirect stays as it is: the word may be a lemma in
/// another dictionary.
///
/// NOTE: the link can be wrong if unrelated words share the word in between, mostly in ja-ja:
/// 申す (to say) > もうす > 帽子 (hat).
///
/// TODO: clear previous discussions about this topic in the codebase
fn link_forms_to_lemma(source: Lang, irs: &mut Tidy) {
    let lemmas: Set<_> = irs.lemma_map.0.keys().map(|k| k.lemma.as_str()).collect();
    let forms = &mut irs.form_map.0;

    // The words that are not lemmas (καθορισμένος), with their lemmas (καθορίζω)
    let mut parents: Map<String, Set<String>> = Map::default();
    for key in forms.keys() {
        if !lemmas.contains(key.uninflected.as_str()) {
            parents.entry(key.uninflected.clone()).or_default();
        }
    }
    for key in forms.keys() {
        if lemmas.contains(key.uninflected.as_str())
            && let Some(found) = parents.get_mut(&page_title(source, &key.inflected))
        {
            found.insert(key.uninflected.clone());
        }
    }
    parents.retain(|_, found| !found.is_empty());

    let to_link: Vec<_> = forms
        .extract_if(.., |key, _| parents.contains_key(&key.uninflected))
        .collect();
    let mut new_forms = FormMap::default();
    for (key, (_, mut rows)) in to_link {
        for row in &mut rows {
            *row = TagRow::new(format!("{} « {}", row.as_str(), key.uninflected));
        }
        for lemma in &parents[&key.uninflected] {
            let (pos, rows) = (key.pos.long(), rows.clone());
            new_forms.insert(lemma, &key.inflected, pos, FormSource::PostProcessed, rows);
        }
    }
    // Keep the forms that already redirect to the lemma as they are
    for (key, value) in new_forms.0 {
        forms.entry(key).or_insert(value);
    }
}

// For now, only diagnostic.
#[allow(unused)]
fn check_orphaned_redirects(irs: &mut Tidy) {
    let mut orphaned_count = 0;
    let total = irs.form_map.len();

    let lemmas_found: Set<_> = irs
        .lemma_map
        .0
        .iter()
        .map(|(key, _)| key.lemma.as_str())
        .collect();

    for (uninfl, _, _, _, _) in irs.form_map.flat_iter() {
        if !lemmas_found.contains(uninfl) {
            // tracing::debug!("{:?} does not exist as lemma", uninfl);
            orphaned_count += 1;
        }
    }

    tracing::error!("{orphaned_count} orphaned_count from {total}");
}

fn postprocess_forms(form_map: &mut FormMap) {
    for (_, _, _, _, rows) in form_map.flat_iter_mut() {
        // Keep only unique rows and remove row subsets
        remove_redundant_tag_rows(rows);

        // Merges
        merge_tag_rows(rows);

        // Sort the tags of each row
        for row in rows.iter_mut() {
            let mut tags: Vec<&str> = row.tags().collect();
            sort_tags(&mut tags);
            *row = TagRow::from_tags(&tags);
        }

        sort_tag_rows(rows);
    }
}

fn is_kana_to_kanji_row(row: &TagRow) -> bool {
    let row = row.as_str();
    // "redirected from" are from "form-of" of wagokanji templates
    // NOTE: the redirected from is error prone since it's used by other logic
    row == "kanji" || row.starts_with("redirected from")
}

fn is_kana_to_kanji_form(rows: &[TagRow]) -> bool {
    rows.iter().any(is_kana_to_kanji_row)
}

fn is_kana_to_kanji_pair(kana: &str, kanji: &str) -> bool {
    is_kana(kana) && has_kanji(kanji)
}

fn collect_kana_to_kanji(form_map: &FormMap) -> Map<String, Vec<String>> {
    let mut map: Map<String, Vec<String>> = Map::default();
    for (uninflected, inflected, _, _, rows) in form_map.flat_iter() {
        // NOTE: because the "redirected from" row is error prone, be sure to only
        // add kana to kanji pairs.
        if is_kana_to_kanji_form(rows) && is_kana_to_kanji_pair(uninflected, inflected) {
            map.entry(uninflected.to_string())
                .or_default()
                .push(inflected.to_string());
        }
    }
    map
}

fn postprocess_japanese_kanji_lemmas(irs: &mut Tidy, kana_to_kanji: &Map<String, Vec<String>>) {
    let mut new_lemmas = LemmaMap::default();
    for (lemma, _, pos, info) in irs.lemma_map.flat_iter() {
        let Some(kanji_writings) = kana_to_kanji.get(lemma) else {
            continue;
        };

        for kanji in kanji_writings {
            new_lemmas.insert(kanji, lemma, pos.long(), info.clone());
        }
    }
    let n_forms_promoted = new_lemmas.len();

    for (key, infos) in new_lemmas.0 {
        let (kanji, kana_reading, pos) = key.unpack();
        // We use the wiktionary link to dedup to avoid inserting twice the same info.
        // Because the link alone includes many etymologies, we also use etymology_text
        // (unrelated to etymology, it could have been any other field), to be less coarse.
        // It is not unfallible (the proper, and expensive, solution would be to hash "info")
        // but should be valid for almost, if not every practical case.
        let mut seen = Set::default();
        for info in infos {
            if seen.insert((info.etymology_text.clone(), info.link_wiktionary.clone())) {
                debug_assert!(is_kana(kana_reading));
                irs.lemma_map.insert(kanji, kana_reading, pos.long(), info);
            }
        }
    }

    // Remove forms that were just promoted to lemmas
    let promoted: Set<&str> = kana_to_kanji
        .values()
        .flatten()
        .map(String::as_str)
        .collect();
    let lemmas: Set<&str> = irs
        .lemma_map
        .0
        .iter()
        .map(|(key, _)| key.lemma.as_str())
        .collect();

    let n_forms_before = irs.form_map.len();
    irs.form_map.0.retain(|key, (_, rows)| {
        // Remove promoted kanji entries entirely
        if promoted.contains(key.uninflected.as_str()) {
            return false;
        }
        // Remove kanji > kana redirections only if the uninflected kanji has a lemma.
        // That is, remove redirection rows, and the form itself if it has no rows.
        if lemmas.contains(key.uninflected.as_str()) {
            rows.retain(|row| !is_kana_to_kanji_row(row))
        }
        !rows.is_empty()
    });
    let n_forms_removed = n_forms_before - irs.form_map.len();

    tracing::debug!(
        "[ja] kanji lemmas: {n_forms_promoted} forms promoted to lemmas, {n_forms_removed} forms removed"
    );
}

fn postprocess_japanese_kanji_forms(
    form_map: &mut FormMap,
    kana_to_kanji: &Map<String, Vec<String>>,
) {
    // Step 1: Collect conjugated kana forms: kana_root -> Vec<(conjugated_kana, pos, rows)>
    // uninflected=kana, inflected=conjugated_kana
    let mut kana_conjugations: Map<String, Vec<(String, String, Vec<TagRow>)>> = Map::default();
    for (uninflected, inflected, pos, _, rows) in form_map.flat_iter() {
        if kana_to_kanji.contains_key(uninflected) {
            kana_conjugations
                .entry(uninflected.to_string())
                .or_default()
                .push((inflected.to_string(), pos.long().to_string(), rows.clone()));
        }
    }

    // Step 2: For each kanji writing, synthesize conjugated kanji forms.
    // Replace the kana root prefix in conjugated_kana with the kanji writing.
    let mut new_forms = FormMap::default();
    for (kana, kanji_writings) in kana_to_kanji {
        let Some(conjugations) = kana_conjugations.get(kana) else {
            continue;
        };
        for kanji in kanji_writings {
            for (conjugated_kana, pos, rows) in conjugations {
                if let Some(inflected_kanji) =
                    replace_kana_prefix_with_kanji(kana, kanji, conjugated_kana)
                {
                    new_forms.insert(
                        kanji,
                        &inflected_kanji,
                        pos,
                        FormSource::PostProcessed,
                        rows.clone(),
                    );
                }
            }
        }
    }

    let n_forms_synthesized = new_forms.len();
    let before = form_map.len();
    for (uninflected, inflected, pos, source, rows) in new_forms.flat_iter() {
        form_map.insert(uninflected, inflected, pos.long(), *source, rows.clone());
    }
    let n_forms_inserted = form_map.len() - before;

    tracing::debug!(
        "[ja] kanji forms: {n_forms_synthesized} synthesized, {n_forms_inserted} inserted (dedup: {})",
        n_forms_synthesized - n_forms_inserted
    );
}

/// Given:
/// - `kana_root`:       "うえかえる"
/// - `kanji_root`:      "植え換える"
/// - `conjugated_kana`: "うえかえない"
///
/// Returns `Some("植え換えない")` by finding the longest shared kana prefix,
/// then prepending the corresponding kanji prefix.
fn replace_kana_prefix_with_kanji(
    kana_root: &str,
    kanji_root: &str,
    conjugated_kana: &str,
) -> Option<String> {
    // Find the longest common prefix (by chars)
    let shared_len = kana_root
        .chars()
        .zip(conjugated_kana.chars())
        .take_while(|(a, b)| a == b)
        .count();

    if shared_len == 0 {
        return None;
    }

    let kana_suffix = &conjugated_kana[kana_root
        .char_indices()
        .nth(shared_len)
        .map_or(kana_root.len(), |(i, _)| i)..];

    // Simple heuristic: strip the non-shared kana suffix from the kanji root,
    // assuming the non-shared kana suffix corresponds to the non-shared kanji suffix.
    let kana_non_shared: String = kana_root.chars().skip(shared_len).collect();
    if kanji_root.ends_with(&kana_non_shared) {
        let kanji_prefix = &kanji_root[..kanji_root.len() - kana_non_shared.len()];
        Some(format!("{kanji_prefix}{kana_suffix}"))
    } else {
        None
    }
}

fn postprocess_japanese_odoriji_lemmas(irs: &mut Tidy) {
    let lemmas: Set<&str> = irs
        .lemma_map
        .0
        .keys()
        .map(|key| key.lemma.as_str())
        .collect();

    let mut new_lemmas = LemmaMap::default();
    for (lemma, reading, pos, info) in irs.lemma_map.flat_iter() {
        let Some(odoriji) = to_odoriji(lemma) else {
            continue;
        };
        if !lemmas.contains(odoriji.as_str()) {
            new_lemmas.insert(&odoriji, reading, pos.long(), info.clone());
        }
    }

    let n_inserted = new_lemmas.len();
    for (key, infos) in new_lemmas.0 {
        let (lemma, reading, pos) = key.unpack();
        for info in infos {
            irs.lemma_map.insert(lemma, reading, pos.long(), info);
        }
    }

    tracing::debug!("[ja] odoriji: {n_inserted} lemmas inserted");
}

/// Replaces the second kanji in a pair of identical kanji with 々.
/// e.g. 種種 -> 種々, 日日 -> 日々
/// Returns None if the word has no repeated kanji pair.
fn to_odoriji(lemma: &str) -> Option<String> {
    let chars: Vec<char> = lemma.chars().collect();
    let mut result = chars.clone();
    let mut found = false;

    for i in 0..chars.len().saturating_sub(1) {
        if is_kanji_c(result[i]) && result[i] == chars[i + 1] {
            result[i + 1] = '々';
            found = true;
        }
    }

    found.then(|| result.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::kaikki::to_tag_rows;

    fn make_test_postprocess_forms(received: &[&str], expected: &[&str]) {
        let mut form_map = FormMap::default();
        let rows = to_tag_rows(received);
        form_map.insert("lemma", "form", "verb", FormSource::Extracted, rows);
        postprocess_forms(&mut form_map);
        let (_, _, _, _, rows) = form_map.flat_iter().next().unwrap();
        assert_eq!(rows, &to_tag_rows(expected));
    }

    #[test]
    fn postprocess_forms_sorts_tags() {
        make_test_postprocess_forms(&["participle past"], &["past participle"]);
    }

    #[test]
    fn postprocess_forms_does_not_repeat_rows() {
        make_test_postprocess_forms(
            &[
                "nominative/accusative plural",
                "plural nominative",
                "plural accusative",
            ],
            &["nominative/accusative plural"],
        );
    }

    #[test]
    fn ja_odoriji() {
        assert_eq!(to_odoriji("日日"), Some("日々".to_string()));
        assert_eq!(to_odoriji("種種"), Some("種々".to_string()));
        assert_eq!(to_odoriji("明明明後日"), Some("明々明後日".to_string()));
        assert_eq!(to_odoriji("子子子子"), Some("子々子々".to_string()));
        assert_eq!(to_odoriji("日"), None);
        assert_eq!(to_odoriji("ここ"), None);
    }

    #[test]
    fn ja_form_promotion_basic() {
        // うえかえる + うえかえない -> 植え換えない
        assert_eq!(
            replace_kana_prefix_with_kanji("うえかえる", "植え換える", "うえかえない"),
            Some("植え換えない".to_string())
        );
    }

    #[test]
    fn ja_form_promotion_full_match() {
        assert_eq!(
            replace_kana_prefix_with_kanji("たべる", "食べる", "たべる"),
            Some("食べる".to_string())
        );
    }

    #[test]
    fn ja_form_promotion_return_none() {
        // completely different kana: no shared prefix -> None
        assert_eq!(
            replace_kana_prefix_with_kanji("たべる", "食べる", "のむ"),
            None
        );
        // kanji root does not end with the non-shared kana -> None
        assert_eq!(
            replace_kana_prefix_with_kanji("いく", "行くX", "いかない"),
            None
        );
    }
}
