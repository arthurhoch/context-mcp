use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

const MAX_PHRASE_WORDS: usize = 5;
const MAX_GROUPS: usize = 12;
const MAX_ALTERNATIVES: usize = 8;

static VOCABULARY: LazyLock<HashMap<String, Vec<String>>> = LazyLock::new(load);

fn load() -> HashMap<String, Vec<String>> {
    let mut vocabulary = HashMap::new();
    for (portuguese, english_aliases) in include_str!("../search_pt_en.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
    {
        let portuguese_forms = forms(portuguese, portuguese_plural(portuguese));
        for english in english_aliases.split('|') {
            let english_forms = forms(english, english_plural(english));
            add_equivalents(&mut vocabulary, &portuguese_forms, &english_forms);
            add_equivalents(&mut vocabulary, &english_forms, &portuguese_forms);
        }
    }
    vocabulary
}

fn forms(phrase: &str, plural: Option<String>) -> Vec<String> {
    let mut forms = vec![phrase.to_owned()];
    forms.extend(plural);
    forms
}

fn add_equivalents(
    vocabulary: &mut HashMap<String, Vec<String>>,
    sources: &[String],
    alternatives: &[String],
) {
    for source in sources {
        let matches = vocabulary.entry(source.clone()).or_default();
        for alternative in alternatives {
            if source != alternative && !matches.contains(alternative) {
                matches.push(alternative.clone());
            }
        }
    }
}

pub fn translation_groups(words: &[String], useful: &[&str]) -> Vec<String> {
    let normalized: Vec<_> = words.iter().map(|word| fold(word)).collect();
    let singular: Vec<_> = normalized.iter().map(|word| singularize(word)).collect();
    let mut groups = Vec::new();
    let mut start = 0;
    while start < words.len() && groups.len() < MAX_GROUPS {
        let max_width = MAX_PHRASE_WORDS.min(words.len() - start);
        let found = (1..=max_width).rev().find_map(|width| {
            if width == 1 && !useful.contains(&words[start].as_str()) {
                return None;
            }
            let end = start + width;
            let phrase = normalized[start..end].join(" ");
            let aliases = VOCABULARY.get(phrase.as_str()).or_else(|| {
                let phrase = singular[start..end].join(" ");
                VOCABULARY.get(phrase.as_str())
            })?;
            let alternatives: Vec<_> = aliases
                .iter()
                .filter(|alias| **alias != phrase)
                .take(MAX_ALTERNATIVES)
                .map(|alias| format!("\"{alias}\""))
                .collect();
            (!alternatives.is_empty()).then_some((end, alternatives))
        });
        let Some((end, alternatives)) = found else {
            start += 1;
            continue;
        };
        start = end;
        let group = format!("({})", alternatives.join(" OR "));
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups
}

fn portuguese_plural(phrase: &str) -> Option<String> {
    let head = phrase.split(' ').next()?;
    if head.len() < 3 || head.ends_with('s') {
        return None;
    }
    let plural = if let Some(stem) = head.strip_suffix("ao") {
        format!("{stem}oes")
    } else if let Some(stem) = head.strip_suffix("al") {
        format!("{stem}ais")
    } else if let Some(stem) = head.strip_suffix("el") {
        format!("{stem}eis")
    } else if head.ends_with(['r', 'z']) {
        format!("{head}es")
    } else {
        format!("{head}s")
    };
    Some(format!("{plural}{}", &phrase[head.len()..]))
}

fn fold(word: &str) -> String {
    word.chars()
        .map(|character| match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            _ => character,
        })
        .collect()
}

fn singularize(word: &str) -> Cow<'_, str> {
    if let Some(stem) = word.strip_suffix("oes") {
        return Cow::Owned(format!("{stem}ao"));
    }
    if word.len() >= 4
        && let Some(stem) = word.strip_suffix('s')
    {
        return Cow::Borrowed(stem);
    }
    Cow::Borrowed(word)
}

fn english_plural(phrase: &str) -> Option<String> {
    let word = phrase.rsplit(' ').next()?;
    if word.len() < 3 || (word.ends_with('s') && !word.ends_with("ss")) {
        return None;
    }
    let plural = if let Some(stem) = phrase.strip_suffix('y')
        && stem
            .as_bytes()
            .last()
            .is_some_and(|byte| !b"aeiou".contains(byte))
    {
        format!("{stem}ies")
    } else if word.ends_with("ss")
        || word.ends_with("sh")
        || word.ends_with("ch")
        || word.ends_with(['x', 'z'])
    {
        format!("{phrase}es")
    } else {
        format!("{phrase}s")
    };
    Some(plural)
}
