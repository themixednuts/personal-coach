//! Pure, deterministic recipe identity, URL canonicalisation, exact content fingerprinting,
//! and dish grouping rules.
//!
//! Three strict layers keep recipe data normalised without silently merging distinct recipes:
//! 1. **Source identity**: [`canonicalize_url`] strips fragments, default ports, `www.`,
//!    trailing slashes and tracking parameters so repeat imports of the same URL resolve
//!    idempotently.
//! 2. **Exact variation identity**: [`canonical_content_payload`] encodes normalized
//!    ingredient amounts, units, items, preparation notes, yield/servings and ordered steps.
//!    Two sources match on exact content *only* when all of these agree; unknown values never
//!    equal known values, and preparation or step differences stay distinct.
//! 3. **Dish grouping**: [`classify_dish_match`] groups concrete variations under a shared
//!    `Dish` when both dish name and core-ingredient overlap meet deterministic thresholds,
//!    while routing uncertain similarity to explicit owner merge suggestions instead of
//!    silently merging.

use std::collections::BTreeSet;

use crate::{
    ingredient_line::{Ingredient, IngredientUsage},
    units::{Dimension, Quantity, base_factor, canonical_unit},
};

const TRACKING_PARAMS: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid", "si", "spm", "yclid",
    "_ga", "_gl", "ref", "ref_src", "share", "source",
];

const STOP_WORDS: &[&str] = &["a", "an", "the", "of", "some", "for"];

const SINGULAR_EXCEPTIONS: &[&str] = &[
    "asparagus",
    "couscous",
    "hummus",
    "molasses",
    "swiss",
    "brussels",
    "grits",
    "series",
];

/// Removable preparation/size/manner/quality descriptors used ONLY when computing
/// dish-level core-ingredient overlap — NEVER stripped from exact variation fingerprints.
pub(crate) const DESCRIPTORS: &[&str] = &[
    "chopped",
    "diced",
    "minced",
    "sliced",
    "grated",
    "shredded",
    "crushed",
    "peeled",
    "beaten",
    "softened",
    "melted",
    "rinsed",
    "drained",
    "cubed",
    "halved",
    "quartered",
    "trimmed",
    "julienned",
    "mashed",
    "toasted",
    "deseeded",
    "pitted",
    "cored",
    "finely",
    "roughly",
    "coarsely",
    "thinly",
    "freshly",
    "lightly",
    "small",
    "medium",
    "large",
    "jumbo",
    "big",
    "fresh",
    "organic",
    "ripe",
];

/// Recipe title fluff words removed only when computing the dish-level grouping key.
const TITLE_FLUFF: &[&str] = &[
    "a",
    "an",
    "the",
    "my",
    "our",
    "best",
    "easy",
    "quick",
    "simple",
    "classic",
    "homemade",
    "weeknight",
    "ultimate",
    "authentic",
    "traditional",
    "favorite",
    "favourite",
    "grandmas",
    "moms",
    "recipe",
    "style",
    "way",
];

/// Universal seasonings/fats/water excluded from core-ingredient overlap denominators when a
/// recipe has enough non-staple ingredients.
const CORE_STAPLES: &[&str] = &[
    "salt",
    "kosher salt",
    "sea salt",
    "table salt",
    "pepper",
    "black pepper",
    "white pepper",
    "salt and pepper",
    "water",
    "cold water",
    "warm water",
    "hot water",
    "ice",
    "oil",
    "olive oil",
    "extra virgin olive oil",
    "vegetable oil",
    "neutral oil",
    "canola oil",
    "cooking oil",
    "butter",
    "unsalted butter",
    "salted butter",
    "sugar",
];

// ---- Text normalisation ----

/// Lower-cases, folds accented Latin characters to ASCII, maps `&` to `and`, drops
/// apostrophes and collapses whitespace.
pub fn fold_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str(" and "),
            '\'' | '’' | '‘' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
                out.push('a')
            }
            'ç' | 'Ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => out.push('i'),
            'ñ' | 'Ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => {
                out.push('o')
            }
            'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => out.push('u'),
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => out.push('y'),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            other => {
                for lower in other.to_lowercase() {
                    out.push(lower);
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Folds text and keeps only lowercase ASCII alphanumeric tokens separated by single spaces.
pub fn normalize_phrase(input: &str) -> String {
    let folded = fold_text(input);
    alnum_tokens(&folded).join(" ")
}

fn alnum_tokens(folded: &str) -> Vec<&str> {
    folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect()
}

pub(crate) fn singularize(token: &str) -> String {
    if SINGULAR_EXCEPTIONS.contains(&token) {
        return token.to_owned();
    }
    match token {
        "leaves" => return "leaf".to_owned(),
        "halves" => return "half".to_owned(),
        "loaves" => return "loaf".to_owned(),
        "calves" => return "calf".to_owned(),
        "chillies" => return "chilli".to_owned(),
        "chilies" => return "chili".to_owned(),
        "cookies" => return "cookie".to_owned(),
        "brownies" => return "brownie".to_owned(),
        "veggies" => return "veggie".to_owned(),
        "smoothies" => return "smoothie".to_owned(),
        _ => {}
    }
    if token.len() > 4 && token.ends_with("ies") {
        return format!("{}y", &token[..token.len() - 3]);
    }
    if token.len() > 4 && token.ends_with("oes") {
        return token[..token.len() - 2].to_owned();
    }
    if token.len() > 4
        && (token.ends_with("ches")
            || token.ends_with("shes")
            || token.ends_with("sses")
            || token.ends_with("xes")
            || token.ends_with("zes"))
    {
        return token[..token.len() - 2].to_owned();
    }
    if token.len() > 3
        && token.ends_with('s')
        && !token.ends_with("ss")
        && !token.ends_with("us")
        && !token.ends_with("is")
    {
        return token[..token.len() - 1].to_owned();
    }
    token.to_owned()
}

/// Single-word leading coordinate modifiers that can precede a comma before the food noun
/// (e.g. `"Boneless, skinless chicken breasts"` or `"Cold, unsalted butter"`). Must NEVER
/// include standalone food nouns.
const LEADING_MODIFIER_WORDS: &[&str] = &[
    "boneless",
    "skinless",
    "bone-in",
    "skin-on",
    "free-range",
    "pasture-raised",
    "grass-fed",
    "wild-caught",
    "room-temperature",
    "low-sodium",
    "low-fat",
    "full-fat",
    "non-fat",
    "nonfat",
    "all-purpose",
    "extra-virgin",
    "thick-cut",
    "thin-cut",
    "center-cut",
    "oven-roasted",
    "sun-dried",
    "stone-ground",
    "cold-pressed",
    "cold",
    "chilled",
    "warm",
    "hot",
    "frozen",
    "thawed",
    "defrosted",
    "unsalted",
    "salted",
    "unsweetened",
    "sweetened",
    "unbleached",
    "raw",
    "cooked",
    "uncooked",
    "roasted",
    "smoked",
    "dried",
    "canned",
    "lean",
    "plain",
    "mild",
    "spicy",
    "seeded",
    "seedless",
    "unpeeled",
    "firmly",
    "loosely",
    "thickly",
    "and",
    "or",
];

/// Two-word leading coordinate modifiers when written without a hyphen
/// (e.g. `"Bone in, skin on chicken thighs"`).
const LEADING_MODIFIER_PHRASES: &[&str] = &[
    "bone in",
    "skin on",
    "free range",
    "pasture raised",
    "grass fed",
    "wild caught",
    "room temperature",
    "low sodium",
    "low fat",
    "full fat",
    "non fat",
    "all purpose",
    "extra virgin",
    "thick cut",
    "thin cut",
    "center cut",
];

fn is_only_leading_modifiers(prefix: &str) -> bool {
    let mut saw_any = false;
    for segment in prefix.split(',') {
        let folded = fold_text(segment);
        let phrase = folded
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if phrase.is_empty() {
            continue;
        }
        saw_any = true;
        let dehyphenated = phrase.replace('-', " ");
        if LEADING_MODIFIER_PHRASES.contains(&dehyphenated.as_str()) {
            continue;
        }
        for word in phrase.split_whitespace() {
            if !DESCRIPTORS.contains(&word) && !LEADING_MODIFIER_WORDS.contains(&word) {
                return false;
            }
        }
    }
    saw_any
}

/// Splits an ingredient phrase into `(item, optional_note)` at the first comma that follows a
/// food noun, preserving coordinate leading adjectives such as `"Bone-in, skin-on chicken
/// thighs"` while still separating post-nominal notes like `"Garlic, minced"` or
/// `"Bone-in, skin-on chicken thighs, patted dry"`. Commas inside parentheses are ignored.
pub fn split_item_and_note(text: &str) -> (&str, Option<&str>) {
    let mut depth = 0usize;
    for (idx, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            ',' if depth == 0 => {
                let before = text[..idx].trim();
                if before.is_empty() || is_only_leading_modifiers(before) {
                    continue;
                }
                let after = text[idx + 1..].trim();
                return (before, (!after.is_empty()).then_some(after));
            }
            _ => {}
        }
    }
    (text.trim(), None)
}

fn strip_parentheticals(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0usize;
    for c in input.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn strip_trademark_tokens(input: &str) -> String {
    input
        .split_whitespace()
        .filter(|token| !token.contains('®') && !token.contains('™'))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Deterministic ingredient name key (folded, trademark tokens and parentheticals removed,
/// post-nominal note after comma removed while keeping coordinate leading modifiers, stop words
/// removed, singularised). Preserves food-identifying descriptors.
pub fn ingredient_name_key(text: &str) -> Option<String> {
    let without_parens = strip_parentheticals(text);
    let (head, _) = split_item_and_note(&without_parens);
    let without_brands = strip_trademark_tokens(head);
    let folded = fold_text(&without_brands);
    let tokens: Vec<String> = alnum_tokens(&folded)
        .into_iter()
        .filter(|token| !STOP_WORDS.contains(token))
        .map(singularize)
        .collect();
    (!tokens.is_empty()).then(|| tokens.join(" "))
}

/// Core ingredient key for dish grouping: strips removable preparation/size/quality descriptors
/// while keeping food-changing qualifiers (`ground`, `dried`, `canned`, `smoked`, etc.).
pub fn core_ingredient_key(ingredient: &Ingredient) -> Option<String> {
    let source = ingredient.item.as_deref().unwrap_or(&ingredient.line);
    Some(without_descriptors(&ingredient_name_key(source)?))
}

/// Drops removable preparation/size/manner/quality descriptor tokens from a name key
/// ("large chopped onion" → "onion"). A key made only of descriptors is kept whole.
pub fn without_descriptors(key: &str) -> String {
    let kept: Vec<&str> = key
        .split_whitespace()
        .filter(|token| !DESCRIPTORS.contains(token))
        .collect();
    if kept.is_empty() {
        key.to_owned()
    } else {
        kept.join(" ")
    }
}

fn filter_core_staples(all: BTreeSet<String>) -> BTreeSet<String> {
    let non_staples: BTreeSet<String> = all
        .iter()
        .filter(|key| !CORE_STAPLES.contains(&key.as_str()))
        .cloned()
        .collect();
    if non_staples.len() >= 2 {
        non_staples
    } else {
        all
    }
}

/// Extracts the core ingredient set used for dish grouping, excluding universal pantry staples
/// when at least two non-staple ingredients exist.
pub fn core_ingredient_set(ingredients: &[Ingredient]) -> BTreeSet<String> {
    let all: BTreeSet<String> = ingredients.iter().filter_map(core_ingredient_key).collect();
    filter_core_staples(all)
}

/// Extracts the core ingredient set from already-computed ingredient name keys (such as stored
/// `recipe_ingredient.name_key`), excluding universal pantry staples when at least two
/// non-staple ingredients exist.
pub fn core_ingredient_set_from_keys<'a>(
    name_keys: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<String> {
    let all: BTreeSet<String> = name_keys
        .into_iter()
        .filter(|key| !key.is_empty())
        .map(without_descriptors)
        .collect();
    filter_core_staples(all)
}

/// Normalised dish name key for grouping: folds accents/punctuation and removes generic
/// recipe-title fluff words (`easy`, `best`, `weeknight`, `classic`, …).
pub fn dish_name_key(name: &str) -> String {
    let folded = fold_text(name);
    let raw_tokens = alnum_tokens(&folded);
    let kept: Vec<String> = raw_tokens
        .iter()
        .copied()
        .filter(|token| !TITLE_FLUFF.contains(token))
        .map(singularize)
        .collect();
    if !kept.is_empty() {
        kept.join(" ")
    } else {
        raw_tokens
            .into_iter()
            .map(singularize)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

// ---- Canonical URL ----

/// Normalises an absolute http(s) URL for source-level deduplication:
/// - lower-cases scheme and host, strips trailing `.` and leading `www.`, drops default ports;
/// - normalises empty path to `/`, collapses duplicate `/`, drops trailing `/` on non-root;
/// - strips `#fragment`;
/// - strips known tracking query parameters and sorts remaining query parameters deterministically.
pub fn canonicalize_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let (scheme_raw, after_scheme) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    // Drop fragment first.
    let without_fragment = after_scheme.split('#').next().unwrap_or(after_scheme);
    let (authority_and_path, query_opt) = match without_fragment.split_once('?') {
        Some((left, right)) => (left, Some(right)),
        None => (without_fragment, None),
    };
    let (authority, path_raw) = match authority_and_path.find('/') {
        Some(idx) => (&authority_and_path[..idx], &authority_and_path[idx..]),
        None => (authority_and_path, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host_raw, port_opt) = split_host_port(authority)?;
    let mut host = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if let Some(stripped) = host.strip_prefix("www.")
        && !stripped.is_empty()
    {
        host = stripped.to_owned();
    }
    if host.is_empty() {
        return None;
    }
    let port_suffix = match port_opt {
        Some("80") if scheme == "http" => String::new(),
        Some("443") if scheme == "https" => String::new(),
        Some(port) => format!(":{port}"),
        None => String::new(),
    };

    // Normalise path: collapse repeated slashes, remove trailing slash unless root.
    let mut path = String::with_capacity(path_raw.len().max(1));
    let mut prev_slash = false;
    for c in path_raw.chars() {
        if c == '/' {
            if !prev_slash {
                path.push('/');
                prev_slash = true;
            }
        } else {
            path.push(c);
            prev_slash = false;
        }
    }
    if path.is_empty() {
        path.push('/');
    } else if path.len() > 1 && path.ends_with('/') {
        path.pop();
    }

    // Filter and sort query parameters.
    let mut kept_params: Vec<(String, Option<String>)> = Vec::new();
    if let Some(query) = query_opt {
        for part in query.split('&') {
            if part.is_empty() {
                continue;
            }
            let (k, v) = match part.split_once('=') {
                Some((k, v)) => (k, Some(v)),
                None => (part, None),
            };
            let key_lower = k.to_ascii_lowercase();
            if key_lower.starts_with("utm_") || TRACKING_PARAMS.contains(&key_lower.as_str()) {
                continue;
            }
            kept_params.push((k.to_owned(), v.map(str::to_owned)));
        }
    }
    kept_params.sort();

    let mut out = format!("{scheme}://{host}{port_suffix}{path}");
    if !kept_params.is_empty() {
        out.push('?');
        for (i, (k, v)) in kept_params.iter().enumerate() {
            if i > 0 {
                out.push('&');
            }
            out.push_str(k);
            if let Some(val) = v {
                out.push('=');
                out.push_str(val);
            }
        }
    }
    Some(out)
}

fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &authority[..=close + 1];
        let rest = &after_open[close + 1..];
        if rest.is_empty() {
            return Some((host, None));
        }
        let port = rest.strip_prefix(':')?;
        return (!port.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
            .then_some((host, Some(port)));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            Some((host, Some(port)))
        }
        Some(_) => None,
        None => Some((authority, None)),
    }
}

// ---- Exact content fingerprint payload ----

/// One ordered step passed into [`canonical_content_payload`].
pub struct FingerprintStep<'a> {
    pub section: Option<&'a str>,
    pub text: &'a str,
}

/// Complete recipe content used to prove exact cross-source equivalence.
pub struct FingerprintInput<'a> {
    pub servings: Option<u32>,
    pub yield_text: Option<&'a str>,
    pub ingredients: &'a [Ingredient],
    pub steps: &'a [FingerprintStep<'a>],
}

fn is_plain_servings_yield(servings: u32, normalized_yield: &str) -> bool {
    if normalized_yield.is_empty() {
        return true;
    }
    let n = servings.to_string();
    let expected = [
        n.clone(),
        format!("{n} serving"),
        format!("{n} servings"),
        format!("serves {n}"),
        format!("serving {n}"),
        format!("servings {n}"),
        format!("yield {n}"),
        format!("yields {n}"),
        format!("yield {n} serving"),
        format!("yield {n} servings"),
        format!("yields {n} serving"),
        format!("yields {n} servings"),
        format!("{n} portion"),
        format!("{n} portions"),
        format!("{n} people"),
        format!("{n} person"),
        format!("makes {n} serving"),
        format!("makes {n} servings"),
    ];
    expected.iter().any(|pattern| pattern == normalized_yield)
}

fn normalize_quantity_unit(qty: Quantity, unit: Option<&str>) -> (i64, String) {
    let Some(unit_raw) = unit.and_then(canonical_unit) else {
        return (qty.milli(), String::new());
    };
    if let Some((dim, _)) = base_factor(&unit_raw) {
        let base_unit = match dim {
            Dimension::Mass => "g",
            Dimension::Volume => "ml",
        };
        if let Some(converted) = qty.convert(&unit_raw, base_unit) {
            return (converted.milli(), base_unit.to_owned());
        }
    }
    (qty.milli(), unit_raw)
}

fn strip_step_prefix(folded: &str) -> &str {
    let trimmed = folded.trim_start();
    if let Some(rest) = trimmed.strip_prefix("step ") {
        let rest = rest.trim_start();
        let digits_end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits_end > 0 {
            let after_digits = &rest[digits_end..];
            let after_punct = after_digits
                .trim_start_matches([':', '.', ')', '-', '–', '—'])
                .trim_start();
            if !after_punct.is_empty() {
                return after_punct;
            }
        }
    }
    let digits_end = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    if digits_end > 0
        && digits_end <= 3
        && let Some(after_digits) = trimmed.get(digits_end..)
        && let Some(first_punct) = after_digits.chars().next()
        && matches!(first_punct, '.' | ')' | ':')
    {
        let after_punct = after_digits[first_punct.len_utf8()..].trim_start();
        if !after_punct.is_empty() {
            return after_punct;
        }
    }
    trimmed
}

/// Builds folded search text for a recipe variation from its display metadata.
pub fn build_search_text(
    name: &str,
    label: Option<&str>,
    area: Option<&str>,
    category: Option<&str>,
    tags: &[String],
) -> String {
    let mut parts = Vec::new();
    let folded_name = fold_text(name);
    if !folded_name.is_empty() {
        parts.push(folded_name);
    }
    for extra in [label, area, category].into_iter().flatten() {
        let folded = fold_text(extra);
        if !folded.is_empty() {
            parts.push(folded);
        }
    }
    for tag in tags {
        let folded = fold_text(tag);
        if !folded.is_empty() {
            parts.push(folded);
        }
    }
    parts.join(" ")
}

/// Produces the deterministic canonical byte payload hashed (SHA-256) into
/// `recipe.content_fingerprint`.
///
/// Exact equivalence requires agreement on:
/// - yield / servings (unknown never equals known),
/// - ordered ingredients with amounts, canonical/converted exact units, item text,
///   preparation notes, and usage (unknown amounts never equal known amounts; preparation
///   notes are NEVER stripped),
/// - ordered steps (with optional section).
///
/// Site branding, titles, URLs, tags and descriptions are intentionally excluded so an exact
/// reprint on a second site reuses the variation while preserving both provenance links.
pub fn canonical_content_payload(input: &FingerprintInput<'_>) -> String {
    let mut out = String::new();
    let norm_yield = input
        .yield_text
        .map(normalize_phrase)
        .filter(|text| !text.is_empty());
    match (input.servings, norm_yield.as_deref()) {
        (Some(n), Some(y)) if is_plain_servings_yield(n, y) => {
            out.push_str(&format!("yield:servings={n}\n"));
        }
        (Some(n), Some(y)) => {
            out.push_str(&format!("yield:servings={n}|text={y}\n"));
        }
        (Some(n), None) => {
            out.push_str(&format!("yield:servings={n}\n"));
        }
        (None, Some(y)) => {
            out.push_str(&format!("yield:servings=unknown|text={y}\n"));
        }
        (None, None) => {
            out.push_str("yield:servings=unknown|text=none\n");
        }
    }

    for (idx, ing) in input.ingredients.iter().enumerate() {
        let usage = IngredientUsage::infer(&ing.line, ing.note.as_deref()).as_str();
        if let Some(qty) = ing.quantity {
            let (base_milli, base_unit) = normalize_quantity_unit(qty, ing.unit.as_deref());
            let max_milli = ing
                .quantity_max
                .map(|max| normalize_quantity_unit(max, ing.unit.as_deref()).0)
                .map_or_else(|| "none".to_owned(), |v| v.to_string());
            let item = ing
                .item
                .as_deref()
                .map(normalize_phrase)
                .unwrap_or_default();
            let note = ing
                .note
                .as_deref()
                .map(normalize_phrase)
                .unwrap_or_default();
            out.push_str(&format!(
                "ing:{idx}:qty={base_milli}|max={max_milli}|unit={base_unit}|item={item}|note={note}|usage={usage}\n"
            ));
        } else {
            let line = normalize_phrase(&ing.line);
            out.push_str(&format!(
                "ing:{idx}:qty=unknown|line={line}|usage={usage}\n"
            ));
        }
    }

    for (idx, step) in input.steps.iter().enumerate() {
        let section = step.section.map(normalize_phrase).unwrap_or_default();
        let folded = fold_text(step.text);
        let text_clean = normalize_phrase(strip_step_prefix(&folded));
        out.push_str(&format!("step:{idx}:sec={section}|text={text_clean}\n"));
    }

    out
}

// ---- Deterministic dish grouping ----

#[derive(Clone, Debug)]
pub struct ExistingDish<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub name_key: &'a str,
    pub aliases: &'a [String],
    pub core_ingredients: &'a BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeCandidate {
    pub dish_id: String,
    pub reason: String,
    pub shared_core_count: usize,
    pub total_core_count: usize,
    pub name_match: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DishMatch {
    /// Deterministic match: attach the new variation to this existing dish.
    Attach { dish_id: String },
    /// Uncertain similarity: create a provisional new dish and record pending merge suggestions.
    Ambiguous { candidates: Vec<MergeCandidate> },
    /// Distinct dish: create a new dish with no merge suggestions.
    NewDish,
}

fn token_set(key: &str) -> BTreeSet<&str> {
    key.split_whitespace().collect()
}

fn ratio(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        num as f64 / den as f64
    }
}

/// Classifies an incoming recipe variation against all existing non-deleted dishes.
///
/// Rules:
/// - **Auto-group (`Attach`)**: unique existing dish whose `name_key` or `aliases` equals
///   `candidate_name_key` AND whose core-ingredient overlap passes the deterministic threshold
///   (`shared >= 2 && (jaccard >= 0.40 || overlap >= 0.50)`, or for tiny recipes with
///   `min_core < 2`, `shared == min_core && min_core >= 1`).
/// - **Ambiguous (`Ambiguous`)**: never silently merged! Triggered when:
///   1. Multiple existing dishes qualify for `Attach`;
///   2. Exact dish-name match, but core-ingredient overlap is below the auto-group threshold;
///   3. Partial dish-name token overlap (`name_jaccard >= 0.50` or (`shared_name >= 2 && name_overlap >= 0.60`))
///      AND moderate core-ingredient overlap (`shared >= 2 && jaccard >= 0.35`);
///   4. Different dish names, but very high core-ingredient overlap (`shared >= 3 && jaccard >= 0.65`).
/// - **Distinct (`NewDish`)**: otherwise.
pub fn classify_dish_match(
    candidate_name_key: &str,
    candidate_core: &BTreeSet<String>,
    existing: &[ExistingDish<'_>],
) -> DishMatch {
    let cand_name_tokens = token_set(candidate_name_key);
    let mut strong_matches: Vec<MergeCandidate> = Vec::new();
    let mut uncertain: Vec<MergeCandidate> = Vec::new();

    for dish in existing {
        let exact_name_match = !candidate_name_key.is_empty()
            && (dish.name_key == candidate_name_key
                || dish.aliases.iter().any(|alias| alias == candidate_name_key));

        let shared_core = candidate_core.intersection(dish.core_ingredients).count();
        let union_core = candidate_core.union(dish.core_ingredients).count();
        let min_core = candidate_core.len().min(dish.core_ingredients.len());
        let core_jaccard = ratio(shared_core, union_core);
        let core_overlap = ratio(shared_core, min_core);

        let core_passes_auto = if min_core < 2 {
            min_core >= 1 && shared_core == min_core
        } else {
            shared_core >= 2 && (core_jaccard >= 0.40 || core_overlap >= 0.50)
        };

        if exact_name_match && core_passes_auto {
            strong_matches.push(MergeCandidate {
                dish_id: dish.id.to_owned(),
                reason: "Multiple existing dishes match this name and ingredients".to_owned(),
                shared_core_count: shared_core,
                total_core_count: union_core,
                name_match: true,
            });
            continue;
        }

        if exact_name_match {
            uncertain.push(MergeCandidate {
                dish_id: dish.id.to_owned(),
                reason: "Same dish name with different core ingredients".to_owned(),
                shared_core_count: shared_core,
                total_core_count: union_core,
                name_match: true,
            });
            continue;
        }

        let dish_name_tokens = token_set(dish.name_key);
        let shared_name = cand_name_tokens.intersection(&dish_name_tokens).count();
        let union_name = cand_name_tokens.union(&dish_name_tokens).count();
        let min_name = cand_name_tokens.len().min(dish_name_tokens.len());
        let name_jaccard = ratio(shared_name, union_name);
        let name_overlap = ratio(shared_name, min_name);
        let partial_name_match = shared_name >= 2 && (name_jaccard >= 0.50 || name_overlap >= 0.60);

        if partial_name_match && shared_core >= 2 && core_jaccard >= 0.35 {
            uncertain.push(MergeCandidate {
                dish_id: dish.id.to_owned(),
                reason: "Similar dish name and overlapping core ingredients".to_owned(),
                shared_core_count: shared_core,
                total_core_count: union_core,
                name_match: false,
            });
            continue;
        }

        if shared_core >= 3 && core_jaccard >= 0.65 {
            uncertain.push(MergeCandidate {
                dish_id: dish.id.to_owned(),
                reason: "Very similar core ingredients under a different name".to_owned(),
                shared_core_count: shared_core,
                total_core_count: union_core,
                name_match: false,
            });
        }
    }

    if strong_matches.len() == 1 {
        return DishMatch::Attach {
            dish_id: strong_matches.remove(0).dish_id,
        };
    }

    if strong_matches.len() > 1 {
        strong_matches.extend(uncertain);
        strong_matches.sort_by(|a, b| a.dish_id.cmp(&b.dish_id));
        return DishMatch::Ambiguous {
            candidates: strong_matches,
        };
    }

    if !uncertain.is_empty() {
        uncertain.sort_by(|a, b| a.dish_id.cmp(&b.dish_id));
        return DishMatch::Ambiguous {
            candidates: uncertain,
        };
    }

    DishMatch::NewDish
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingredient_line::parse;

    #[test]
    fn canonicalize_url_strips_tracking_ports_www_fragments_and_sorts_query() {
        assert_eq!(
            canonicalize_url(
                " https://WWW.Cook.Example:443/recipes/soup/?utm_source=ig&fbclid=abc#notes "
            )
            .as_deref(),
            Some("https://cook.example/recipes/soup")
        );
        assert_eq!(
            canonicalize_url("http://Cook.Example:80/r?b=2&utm_campaign=x&a=1").as_deref(),
            Some("http://cook.example/r?a=1&b=2")
        );
        assert_eq!(
            canonicalize_url("https://cook.example:8443/r//soup/").as_deref(),
            Some("https://cook.example:8443/r/soup")
        );
        assert_eq!(
            canonicalize_url("https://cook.example").as_deref(),
            Some("https://cook.example/")
        );
        assert_eq!(canonicalize_url("ftp://cook.example/soup"), None);
    }

    #[test]
    fn exact_content_fingerprint_matches_equivalent_units_but_preserves_amounts_prep_yield_and_steps()
     {
        let base_ingredients = vec![
            parse("1 lb chicken thighs"),
            parse("1 yellow onion, diced"),
            parse("1/2 tsp kosher salt"),
        ];
        let base_steps = [
            FingerprintStep {
                section: None,
                text: "Step 1: Brown the chicken.",
            },
            FingerprintStep {
                section: None,
                text: "Step 2: Simmer with onion for 25 minutes.",
            },
        ];
        let base = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: Some("4 servings"),
            ingredients: &base_ingredients,
            steps: &base_steps,
        });

        // Equivalent exact reprint with different unit spelling/conversion & yield phrasing.
        let reprint_ingredients = vec![
            parse("16 oz chicken thighs"),
            parse("1 yellow onion, diced"),
            parse("0.5 teaspoon kosher salt"),
        ];
        let reprint_steps = [
            FingerprintStep {
                section: None,
                text: "1. Brown the chicken.",
            },
            FingerprintStep {
                section: None,
                text: "2. Simmer with onion for 25 minutes.",
            },
        ];
        let reprint = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: Some("Serves 4"),
            ingredients: &reprint_ingredients,
            steps: &reprint_steps,
        });
        assert_eq!(base, reprint);

        // Different quantity -> distinct variation.
        let more_chicken_ings = vec![
            parse("2 lb chicken thighs"),
            parse("1 yellow onion, diced"),
            parse("1/2 tsp kosher salt"),
        ];
        let more_chicken = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: Some("4 servings"),
            ingredients: &more_chicken_ings,
            steps: &base_steps,
        });
        assert_ne!(base, more_chicken);

        // Different preparation note -> distinct variation.
        let sliced_onion_ings = vec![
            parse("1 lb chicken thighs"),
            parse("1 yellow onion, sliced"),
            parse("1/2 tsp kosher salt"),
        ];
        let sliced_onion = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: Some("4 servings"),
            ingredients: &sliced_onion_ings,
            steps: &base_steps,
        });
        assert_ne!(base, sliced_onion);

        // Unknown servings never equals known servings.
        let unknown_yield = canonical_content_payload(&FingerprintInput {
            servings: None,
            yield_text: None,
            ingredients: &base_ingredients,
            steps: &base_steps,
        });
        assert_ne!(base, unknown_yield);

        // Reordered or different steps -> distinct variation.
        let swapped_steps = [
            FingerprintStep {
                section: None,
                text: "Step 1: Simmer with onion for 25 minutes.",
            },
            FingerprintStep {
                section: None,
                text: "Step 2: Brown the chicken.",
            },
        ];
        let swapped = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: Some("4 servings"),
            ingredients: &base_ingredients,
            steps: &swapped_steps,
        });
        assert_ne!(base, swapped);

        // Leading cooking numbers without step punctuation must not be stripped.
        let timing_a = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: None,
            ingredients: &base_ingredients,
            steps: &[FingerprintStep {
                section: None,
                text: "2 minutes before serving, add herbs.",
            }],
        });
        let timing_b = canonical_content_payload(&FingerprintInput {
            servings: Some(4),
            yield_text: None,
            ingredients: &base_ingredients,
            steps: &[FingerprintStep {
                section: None,
                text: "5 minutes before serving, add herbs.",
            }],
        });
        assert_ne!(timing_a, timing_b);
    }

    #[test]
    fn dish_grouping_attaches_high_confidence_and_flags_ambiguous_without_merging() {
        let soup_core = core_ingredient_set(&[
            parse("1 cup red lentils"),
            parse("1 can crushed tomatoes"),
            parse("1 yellow onion, diced"),
            parse("3 cloves garlic, minced"),
            parse("1 tsp ground cumin"),
            parse("1 tsp kosher salt"),
        ]);
        let existing = vec![ExistingDish {
            id: "dish-soup",
            name: "Weeknight Tomato Lentil Soup",
            name_key: "tomato lentil soup",
            aliases: &[],
            core_ingredients: &soup_core,
        }];

        // 1. Same dish name + overlapping core ingredients -> Attach (distinct variation under same dish).
        let variation_core = core_ingredient_set(&[
            parse("2 cups red lentils"),
            parse("2 cans crushed tomatoes"),
            parse("1 yellow onion, sliced"),
            parse("4 cloves garlic"),
            parse("1 tsp smoked paprika"),
        ]);
        assert_eq!(
            classify_dish_match(
                &dish_name_key("Easy Classic Tomato Lentil Soup"),
                &variation_core,
                &existing
            ),
            DishMatch::Attach {
                dish_id: "dish-soup".to_owned()
            }
        );

        // 2. Same dish name, divergent ingredients -> Ambiguous (do NOT auto-merge).
        let divergent_core = core_ingredient_set(&[
            parse("1 cup green lentils"),
            parse("4 slices bacon"),
            parse("2 cups kale"),
            parse("2 russet potatoes"),
        ]);
        match classify_dish_match(
            &dish_name_key("Tomato Lentil Soup"),
            &divergent_core,
            &existing,
        ) {
            DishMatch::Ambiguous { candidates } => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].dish_id, "dish-soup");
                assert!(candidates[0].name_match);
            }
            other => panic!("expected Ambiguous, got {other:?}"),
        }

        // 3. Similar dish name + moderate overlap -> Ambiguous.
        let spiced_core = core_ingredient_set(&[
            parse("1 cup red lentils"),
            parse("1 yellow onion"),
            parse("3 cloves garlic"),
            parse("1 cup coconut milk"),
            parse("1 tbsp fresh ginger"),
        ]);
        match classify_dish_match(
            &dish_name_key("Spiced Red Lentil Soup"),
            &spiced_core,
            &existing,
        ) {
            DishMatch::Ambiguous { candidates } => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].dish_id, "dish-soup");
                assert!(!candidates[0].name_match);
            }
            other => panic!("expected Ambiguous, got {other:?}"),
        }

        // 4. Different dish name + very high core overlap -> Ambiguous.
        let alias_name_core = core_ingredient_set(&[
            parse("1 cup red lentils"),
            parse("1 can crushed tomatoes"),
            parse("1 yellow onion"),
            parse("3 cloves garlic"),
            parse("1 tsp ground cumin"),
        ]);
        match classify_dish_match(
            &dish_name_key("Mediterranean Dal Stew"),
            &alias_name_core,
            &existing,
        ) {
            DishMatch::Ambiguous { candidates } => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].dish_id, "dish-soup");
            }
            other => panic!("expected Ambiguous, got {other:?}"),
        }

        // 5. Completely unrelated dish -> NewDish.
        let salad_core = core_ingredient_set(&[
            parse("2 cucumbers, sliced"),
            parse("1/4 cup feta"),
            parse("2 tbsp dill"),
        ]);
        assert_eq!(
            classify_dish_match(
                &dish_name_key("Simple Cucumber Salad"),
                &salad_core,
                &existing
            ),
            DishMatch::NewDish
        );
    }

    #[test]
    fn ingredient_name_key_preserves_coordinate_modifiers_and_fixes_plurals_and_brands() {
        assert_eq!(
            split_item_and_note("Bone-in, skin-on chicken thighs"),
            ("Bone-in, skin-on chicken thighs", None)
        );
        assert_eq!(
            split_item_and_note("Bone-in, skin-on chicken thighs, patted dry"),
            ("Bone-in, skin-on chicken thighs", Some("patted dry"))
        );
        assert_eq!(
            split_item_and_note("Boneless, skinless chicken breasts, cubed"),
            ("Boneless, skinless chicken breasts", Some("cubed"))
        );
        assert_eq!(
            split_item_and_note("Garlic, minced"),
            ("Garlic", Some("minced"))
        );
        assert_eq!(
            split_item_and_note("Bones, for stock"),
            ("Bones", Some("for stock"))
        );
        assert_eq!(
            ingredient_name_key("Bone-in, skin-on chicken thighs").as_deref(),
            Some("bone in skin on chicken thigh")
        );
        assert_eq!(
            ingredient_name_key("Ancho Chillies").as_deref(),
            Some("ancho chilli")
        );
        assert_eq!(
            ingredient_name_key("Chocolate Chip Cookies").as_deref(),
            Some("chocolate chip cookie")
        );
        assert_eq!(
            ingredient_name_key("Kikkoman® Soy Sauce").as_deref(),
            Some("soy sauce")
        );
        assert_eq!(
            ingredient_name_key("Brand™ Cream Cheese, softened").as_deref(),
            Some("cream cheese")
        );
    }
}
