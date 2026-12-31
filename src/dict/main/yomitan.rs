//! How to convert the intermediate representation into a [`YomitanDict`].

use crate::{
    Set,
    cli::LangSpecs,
    dict::{
        main::{
            ir::{
                FormMap, GlossInfo, GlossTree, LemmaInfo, LemmaMap, NORMALIZED_LANGS, Tidy,
                normalize_orthography,
            },
            locale::{
                localize_etymology_string, localize_examples_string, localize_grammar_string,
            },
        },
        rules::rule_identifiers,
    },
    lang::Lang,
    models::{
        kaikki::{Example, Linkage, Offset, Tag},
        yomitan::{
            BacklinkContent, BacklinkContentKind, DetailedDefinition, GenericNode, LangAttr, NTag,
            Node, TagInfo, TermBankEntry, TermBankEntryForm, YomitanDict, wrap,
        },
    },
    tags::{Pos, find_tag_in_bank, localize_tag, localize_tag_info},
};

pub fn to_yomitan_impl(langs: LangSpecs, irs: &Tidy) -> YomitanDict {
    let mut forms = to_yomitan_forms(langs.source, &irs.form_map);
    if NORMALIZED_LANGS.contains(&langs.source) {
        forms.extend(links_without_diacritics(langs.source, &irs.lemma_map));
    }
    YomitanDict::new(
        to_yomitan_lemmas(langs.source, langs.target, &irs.lemma_map),
        forms,
        vec![],
    )
}

#[tracing::instrument(skip_all, level = "trace")]
fn to_yomitan_lemmas(source: Lang, target: Lang, lemma_map: &LemmaMap) -> Vec<TermBankEntry> {
    lemma_map
        .flat_iter()
        .map(move |(lemma, reading, pos, info)| {
            to_yomitan_lemma(source, target, lemma, reading, pos, info)
        })
        .collect()
}

fn to_yomitan_lemma(
    source: Lang,
    target: Lang,
    lemma: &str,
    reading: &str,
    pos: Pos,
    info: &LemmaInfo,
) -> TermBankEntry {
    let common_tag_infos_found = get_found_tags(pos, info);
    let common_short_tags_found: Vec<_> = common_tag_infos_found
        .iter()
        .map(|tag_info| tag_info.short_tag.clone())
        .collect();
    let definition_tags: Vec<_> = common_tag_infos_found
        .into_iter()
        .map(|mut tag_info| {
            localize_tag_info(target, &mut tag_info);
            tag_info
        })
        .collect();

    let mut detailed_definition_content = Node::new_array();

    if info.etymology_text.is_some() || info.head_info_text.is_some() {
        detailed_definition_content.push(structured_preamble(
            target,
            info.etymology_text.clone(),
            info.head_info_text.clone(),
        ));
    }

    detailed_definition_content.push(structured_glosses(
        source,
        target,
        &info.gloss_tree,
        &common_short_tags_found,
    ));

    if let Some(related_words_node) = structured_related_words(source, info) {
        detailed_definition_content.push(related_words_node);
    }

    detailed_definition_content.push(structured_backlink(
        info.link_wiktionary.clone(),
        info.link_kaikki.clone(),
    ));

    TermBankEntry::new(
        lemma.to_string(),
        reading.to_string(),
        definition_tags,
        rule_identifiers(source, lemma, &common_short_tags_found),
        vec![DetailedDefinition::structured(detailed_definition_content)],
    )
}

/// Extracts and normalizes tags associated with a lemma.
///
/// This function collects tags from three sources:
/// 1. The provided part-of-speech (`pos`) - always included first
/// 2. Top-level tags from `LemmaInfo` (`info.tags`) - usu. non-En edition
/// 3. Tags common to all senses in `info.gloss_tree` - usu. En edition
///
/// For sense-level tags, only those present in *every* gloss are kept
/// (set intersection across all gloss entries).
fn get_found_tags(pos: Pos, info: &LemmaInfo) -> Vec<TagInfo> {
    let common_tags_iter = info
        .gloss_tree
        .values()
        .map(|g| Set::from_iter(g.tags.iter().map(String::as_str)))
        .reduce(|acc, set| acc.intersection(&set).copied().collect::<Set<&str>>())
        .unwrap() // a non-empty gloss_tree has at least one gloss
        .into_iter();

    // There can be duplicates. For instance, adjective is both a pos and a tag
    // in the English edition for many Latin entries.
    let mut seen = Set::default();

    std::iter::once(pos.long())
        .chain(info.tags.iter().map(String::as_str)) // top level tags (the non-En preferred way)
        .chain(common_tags_iter)
        .filter_map(find_tag_in_bank)
        .filter(|tag_info| seen.insert(tag_info.short_tag.clone()))
        .collect()
}

fn build_details_entry(ty: &str, ty_loc: &str, content: String) -> Node {
    wrap(
        NTag::Details,
        &format!("details-entry-{ty}"),
        Node::Array(vec![
            wrap(NTag::Summary, "summary-entry", Node::Text(ty_loc.into())),
            wrap(NTag::Div, &format!("{ty}-content"), Node::Text(content)),
        ]),
    )
}

fn structured_preamble(
    target: Lang,
    etymology_text: Option<String>,
    head_info_text: Option<String>,
) -> Node {
    let mut preamble_content = Node::new_array();
    if let Some(head_info_text) = head_info_text {
        let ty_loc = localize_grammar_string(target);
        preamble_content.push(build_details_entry("Grammar", ty_loc, head_info_text));
    }
    if let Some(etymology_text) = etymology_text {
        let ty_loc = localize_etymology_string(target);
        preamble_content.push(build_details_entry("Etymology", ty_loc, etymology_text));
    }

    wrap(
        NTag::Div,
        "",
        wrap(NTag::Div, "preamble", preamble_content).into_array_node(),
    )
}

fn structured_backlink(wlink: String, klink: String) -> Node {
    wrap(
        NTag::Div,
        "backlink",
        Node::Array(vec![
            Node::Backlink(BacklinkContent::new(wlink, BacklinkContentKind::Wiktionary)),
            Node::Text(" | ".into()), // JMdict uses this separator
            Node::Backlink(BacklinkContent::new(klink, BacklinkContentKind::Kaikki)),
        ]),
    )
}

fn structured_glosses(
    source: Lang,
    target: Lang,
    gloss_tree: &GlossTree,
    common_short_tags_found: &[Tag],
) -> Node {
    GenericNode::new(
        NTag::Ol,
        "glosses",
        Node::Array(
            gloss_tree
                .iter()
                .map(|(gloss, gloss_info)| {
                    let mut nodes = Vec::new();
                    push_gloss_nodes(
                        source,
                        target,
                        gloss,
                        gloss_info,
                        common_short_tags_found,
                        0,
                        &mut nodes,
                    );
                    wrap(NTag::Li, "", Node::Array(nodes))
                })
                .collect(),
        ),
    )
    .with_lang(target)
    .into_node()
}

// Recursive helper ~ should return Node for consistency
fn structured_glosses_go(
    source: Lang,
    target: Lang,
    gloss_tree: &GlossTree,
    common_short_tags_found: &[Tag],
    level: usize,
) -> Vec<Node> {
    let mut nested = Vec::new();

    for (gloss, gloss_info) in gloss_tree {
        push_gloss_nodes(
            source,
            target,
            gloss,
            gloss_info,
            common_short_tags_found,
            level,
            &mut nested,
        );
    }

    nested
}

/// Append the nodes of a single gloss: the gloss itself, then a nested list of its
/// children, if any.
fn push_gloss_nodes(
    source: Lang,
    target: Lang,
    gloss: &str,
    gloss_info: &GlossInfo,
    common_short_tags_found: &[Tag],
    level: usize,
    nested: &mut Vec<Node>,
) {
    let html_tag = if level == 0 { NTag::Div } else { NTag::Li };

    // Tags/topics that are not common to all glosses (i.e. specific to this gloss)
    let minimal_tags: Vec<_> = gloss_info
        .tags
        .iter()
        .chain(gloss_info.topics.iter())
        .filter(|&tag| !common_short_tags_found.contains(tag))
        .cloned()
        .collect();

    let mut level_content = Node::new_array();

    if let Some(structured_tags) = structured_tags(target, &minimal_tags, common_short_tags_found) {
        level_content.push(structured_tags);
    }

    level_content.push(Node::Text(gloss.into()));

    if !gloss_info.examples.is_empty() {
        level_content.push(structured_examples(source, target, &gloss_info.examples));
    }

    nested.push(wrap(html_tag, "", level_content));

    let Some(children) = &gloss_info.children else {
        return;
    };

    // We don't want tags from the parent appearing again in the children
    let mut new_common_short_tags_found = minimal_tags;
    new_common_short_tags_found.extend_from_slice(common_short_tags_found);

    nested.push(wrap(
        NTag::Ul,
        "",
        Node::Array(structured_glosses_go(
            source,
            target,
            children,
            &new_common_short_tags_found,
            level + 1,
        )),
    ));
}

/// Structure inner tags.
///
/// We sort them ourselves since yomitan only sorts top-level tags.
///
/// cf [`crate::models::yomitan::TagInfo`]
fn structured_tags(target: Lang, tags: &[Tag], common_short_tags_found: &[Tag]) -> Option<Node> {
    let mut tag_infos: Vec<_> = tags
        .iter()
        .filter_map(|tag| {
            let tag_info = find_tag_in_bank(tag)?;
            if common_short_tags_found.contains(&tag_info.short_tag) {
                None
            } else {
                Some(tag_info)
            }
        })
        .collect();

    tag_infos.sort_unstable_by_key(|t| t.sort_order);

    let structured_tags_content: Vec<_> = tag_infos
        .into_iter()
        .map(|tag_info| {
            let (short_tag, long_tag) = match localize_tag(target, &tag_info.short_tag) {
                Some((short, long)) => (short.to_string(), long.to_string()),
                None => (tag_info.short_tag, tag_info.long_tag),
            };
            GenericNode::new(NTag::Span, "tag", Node::Text(short_tag))
                .with_title(long_tag)
                .with_category(&tag_info.category)
                .into_node()
        })
        .collect();

    if structured_tags_content.is_empty() {
        None
    } else {
        Some(wrap(
            NTag::Div,
            "tags",
            Node::Array(structured_tags_content),
        ))
    }
}

fn structured_examples(source: Lang, target: Lang, examples: &[Example]) -> Node {
    debug_assert!(!examples.is_empty());

    let localized_label = wrap(
        NTag::Summary,
        "summary-entry",
        Node::Text(localize_examples_string(target, examples.len())),
    );

    wrap(
        NTag::Details,
        "details-entry-examples",
        Node::Array(
            std::iter::once(localized_label)
                .chain(
                    examples
                        .iter()
                        .map(|example| structured_example(source, target, example)),
                )
                .collect(),
        ),
    )
}

// TODO: change a-b-c into a more descriptive name: text/translation/ref
fn structured_example(source: Lang, target: Lang, example: &Example) -> Node {
    let mut structured_example_content = GenericNode::new(
        NTag::Div,
        "example-sentence-a",
        structured_example_text(&example.text, &example.bold_text_offsets),
    )
    .with_lang(example.lang.map_or_else(|| source.into(), LangAttr::from))
    .into_node()
    .into_array_node();

    if !example.translation.is_empty() {
        structured_example_content.push(
            GenericNode::new(
                NTag::Div,
                "example-sentence-b",
                structured_example_text(&example.translation, &example.bold_translation_offsets),
            )
            .with_lang(target)
            .into_node(),
        );
    }

    if !example.reference.is_empty() {
        let reference = example
            .reference
            .strip_suffix(':')
            .unwrap_or(&example.reference)
            .to_string();
        structured_example_content.push(
            GenericNode::new(NTag::Div, "example-sentence-c", Node::Text(reference))
                .with_lang(target)
                .into_node(),
        );
    }

    wrap(
        NTag::Div,
        "extra-info",
        wrap(NTag::Div, "example-sentence", structured_example_content),
    )
}

/// Wraps in `NTag::Span` bold ranges if there are any.
///
/// Note that wiktextract only extracts bold offsets for Examples.
fn structured_example_text(text: &str, offsets: &[Offset]) -> Node {
    if offsets.is_empty() {
        return Node::Text(text.to_string());
    }

    let chars: Vec<_> = text.chars().collect();
    let upto = chars.len();

    let offsets = sanitize_offsets(offsets, upto);
    if offsets.is_empty() {
        return Node::Text(text.to_string());
    }

    let mut content = Node::new_array();
    let mut last = 0;

    for (start, end) in offsets {
        // Push what comes before the bold offset
        if last < start {
            content.push(Node::Text(chars[last..start].iter().collect()));
        }

        // Push the bold offset
        content.push(wrap(
            NTag::Span,
            "bold-text",
            Node::Text(chars[start..end].iter().collect()),
        ));

        last = end;
    }

    if last < chars.len() {
        content.push(Node::Text(chars[last..].iter().collect()));
    }

    content
}

fn structured_related_words(source: Lang, info: &LemmaInfo) -> Option<Node> {
    let nodes: Vec<Node> = structured_linkages(
        &info.synonyms,
        ["synonyms", "synonyms-list", "synonym-item"],
    )
    .into_iter()
    .chain(structured_linkages(
        &info.antonyms,
        ["antonyms", "antonyms-list", "antonym-item"],
    ))
    .chain(structured_linkages(
        &info.coordinate_terms,
        [
            "coordinate-terms",
            "coordinate-terms-list",
            "coordinate-term-item",
        ],
    ))
    .collect();
    if nodes.is_empty() {
        return None;
    }

    Some(
        GenericNode::new(NTag::Div, "related-words", Node::Array(nodes))
            .with_lang(source)
            .into_node(),
    )
}

fn structured_linkages(
    words: &[Linkage],
    [container, list_content, item_content]: [&str; 3],
) -> Option<Node> {
    if words.is_empty() {
        return None;
    }

    Some(wrap(
        NTag::Div,
        container,
        wrap(
            NTag::Ul,
            list_content,
            Node::Array(
                words
                    .iter()
                    .map(|word| wrap(NTag::Li, item_content, Node::Text(word.word.clone())))
                    .collect(),
            ),
        ),
    ))
}

/// Returns only valid, non-overlapping offsets within bounds of `upto`.
///
/// We ASSUME that offsets are sorted by start. That is, given [O1, O2, ...] with
/// O1 = (a, b) and O2 = (c, d), we assume a <= c etc.
///
/// Merges offsets with a non-trivial intersection. That is, if O1 and O2 overlap, we merge into
/// O3 = (a, max(b, d)).
fn sanitize_offsets(offsets: &[Offset], upto: usize) -> Vec<Offset> {
    let mut sanitized: Vec<Offset> = Vec::new();
    for &(start, end) in offsets {
        debug_assert!(start < end);
        if end > upto {
            // Out of bound offset: skip
            continue;
        }
        match sanitized.last_mut() {
            Some(prev) if start < prev.1 => prev.1 = prev.1.max(end),
            _ => sanitized.push((start, end)),
        }
    }
    sanitized
}

#[tracing::instrument(skip_all, level = "trace")]
fn to_yomitan_forms(source: Lang, form_map: &FormMap) -> Vec<TermBankEntryForm> {
    form_map
        .flat_iter()
        .map(move |(uninflected, inflected, pos, _, rows)| {
            // There needs to be DetailedDefinition per row because yomitan reads
            // multiple tags in a single Inflection as a causal inflection chain.
            let deinflection_definitions: Vec<_> = rows
                .iter()
                .map(|row| {
                    DetailedDefinition::Inflection((
                        uninflected.to_string(),
                        vec![row.as_str().to_string()],
                    ))
                })
                .collect();

            let normalized_inflected = normalize_orthography(source, inflected);
            let reading = if normalized_inflected == inflected {
                String::new()
            } else {
                inflected.to_string()
            };

            // It is unclear if we just want to pass the pos here since tags
            // may only be relevant for some deinflected words and not others.
            // The changes are minimal, at any rate.
            let mut seen = Set::default();
            let short_tags: Vec<_> = std::iter::once(pos.long())
                .chain(rows.iter().flat_map(|row| row.tags()))
                .filter_map(find_tag_in_bank)
                .map(|tag| tag.short_tag)
                .filter(|short_tag| seen.insert(short_tag.clone()))
                .collect();

            TermBankEntryForm::new(
                normalized_inflected,
                reading,
                rule_identifiers(source, uninflected, &short_tags),
                deinflection_definitions,
            )
        })
        .collect()
}

/// Link the lemmas without diacritics to the lemma, to find them if the text has no accents or, in
/// Yomitan, different ones.
///
/// Ex. αγρος > ἀγρός, to find ἀγρός from αγρος and, in Yomitan, from ἀγρὸς
fn links_without_diacritics(source: Lang, lemma_map: &LemmaMap) -> Vec<TermBankEntryForm> {
    let lemmas: Set<_> = lemma_map.flat_iter().map(|(lemma, ..)| lemma).collect();
    lemmas
        .into_iter()
        .filter_map(|lemma| {
            let normalized = normalize_orthography(source, lemma);
            (normalized != lemma).then(|| {
                let link = DetailedDefinition::Inflection((lemma.to_string(), vec![]));
                TermBankEntryForm::new(normalized, String::new(), String::new(), vec![link])
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::sanitize_offsets;

    #[test]
    fn offset_base() {
        assert_eq!(sanitize_offsets(&[], 10), vec![]);
        assert_eq!(
            sanitize_offsets(&[(0, 2), (3, 5)], 10),
            vec![(0, 2), (3, 5)]
        );
    }

    #[test]
    fn offset_out_of_bounds() {
        assert_eq!(sanitize_offsets(&[(0, 2), (3, 20)], 10), vec![(0, 2)]);
    }

    #[test]
    fn offset_overlap() {
        // 1. b == c, treated as non-overlapping
        assert_eq!(
            sanitize_offsets(&[(0, 2), (2, 4)], 10),
            vec![(0, 2), (2, 4)]
        );

        // 2. a == c, keep larger
        assert_eq!(sanitize_offsets(&[(10, 12), (10, 13)], 20), vec![(10, 13)]);

        // 3. b == d, keep larger
        assert_eq!(sanitize_offsets(&[(10, 12), (11, 12)], 20), vec![(10, 12)]);

        // 4. Inner is smaller - discard it
        assert_eq!(sanitize_offsets(&[(0, 10), (2, 5)], 20), vec![(0, 10)]);

        // 5. a < c < b < d - merge into (a, d)
        assert_eq!(sanitize_offsets(&[(0, 5), (3, 8)], 20), vec![(0, 8)]);
    }
}
