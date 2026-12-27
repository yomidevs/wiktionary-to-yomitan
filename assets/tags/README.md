# Tag order

*December 2026*

`tag_order.json` follows the order of the definitions in the English Wiktionary. Using the English edition is an
arbitrary choice, made because wiktextract normalizes the tags to English.

## Methodology

Wiktionary has no written rule (see [Template:inflection of](https://en.wiktionary.org/wiki/Template:inflection_of)), so
we counted which group comes first in the `form-of` definitions of 24 languages (kaikki). For example, *bonam*:

1. Definition: `accusative feminine singular of bonus`
2. Groups: case, gender, number
3. Adds one to: case > gender, case > number, gender > number

*Wordings* counts each different text once per language, since bots repeat them. *Languages* is how many prefer each
order.

| First | Then | Definitions | Wordings | Languages |
|---|---|---|---|---|
| person | number | 1436940 : 9 | 12741 : 9 | 21 : 0 |
| definitiveness | case | 15506 : 732 | 222 : 65 | 6 : 2 |
| verbTypeGerman | case | 284784 : 294 | 234 : 34 | 2 : 1 |
| case | gender | 551496 : 28169 | 1083 : 745 | 12 : 4 |
| gender | number | 726084 : 3264 | 1528 : 362 | 18 : 1 |
| animacy | number | 4246 : 185 | 83 : 32 | 5 : 2 |
| number | comparativeForm | 126894 : 15 | 45 : 7 | 4 : 0 |
| number | tense | 1332416 : 90 | 11424 : 62 | 20 : 0 |
| tense | verbVoice | 580864 : 2470 | 1178 : 162 | 13 : 2 |
| verbVoice | verbMood | 466677 : 486 | 753 : 150 | 14 : 0 |
| verbMood | verbAspect | 138167 : 471 | 112 : 72 | 4 : 3 |
| verbVoice | verbNonFinite | 99843 : 0 | 234 : 0 | 13 : 0 |

## Shortcomings

We want the JSON to be the single source of truth, without exceptions in the code, so we chose the order that is better
for most languages. Its known issues:

- With a person, Wiktionary puts the number right after it: `third-person singular masculine` (142 definitions to 5), but
  we write `third-person masculine singular`. This mostly affects Arabic.
- Gender goes before animacy, although the data slightly prefers the opposite (24 wordings to 19).
- `formality` and `modifier` were not measured.
- The merges use the same order. Another one barely changes the number of rows, and none is best for all languages.

See [docs/tags.md](../../docs/tags.md#tag-order) for how the file is used.
