//! schema.org `Recipe` extraction from a web page: JSON-LD first (including `@graph`, arrays
//! and nested objects), then a small microdata reader. Values are normalised but never
//! invented: anything the page doesn't state stays `None`.

use coach_core::{
    food::Nutrients,
    recipe::{DeclaredNutrition, DeclaredNutritionBasis},
};
use serde_json::{Map, Value};

use super::Step;

#[derive(Debug, Default, PartialEq)]
pub struct Extracted {
    pub name: String,
    pub description: Option<String>,
    pub source_name: Option<String>,
    /// As written on the page; may be relative.
    pub image: Option<String>,
    pub ingredients: Vec<String>,
    pub steps: Vec<Step>,
    pub servings: Option<u32>,
    pub yield_text: Option<String>,
    pub total_minutes: Option<u32>,
    pub prep_minutes: Option<u32>,
    pub cook_minutes: Option<u32>,
    pub category: Option<String>,
    pub cuisine: Option<String>,
    pub tags: Vec<String>,
    pub nutrition: Option<DeclaredNutrition>,
}

pub fn extract(html: &str) -> Option<Extracted> {
    let recipe = json_ld_blocks(html)
        .into_iter()
        .filter_map(parse_block)
        .find_map(|value| find_recipe(&value, 0).cloned())
        .or_else(|| microdata(html))?;
    let mut extracted = normalise(&recipe)?;
    if extracted.source_name.is_none() {
        extracted.source_name = meta_content(html, "og:site_name");
    }
    Some(extracted)
}

// ---- JSON-LD ----

fn json_ld_blocks(html: &str) -> Vec<&str> {
    // ASCII lower-casing keeps byte offsets, so indexes into `lower` index `html` too.
    let lower = html.to_ascii_lowercase();
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<script").map(|at| from + at) {
        let Some(open_end) = lower[start..].find('>').map(|at| start + at) else {
            break;
        };
        let Some(close) = lower[open_end..].find("</script").map(|at| open_end + at) else {
            break;
        };
        if lower[start..open_end].contains("application/ld+json") {
            blocks.push(&html[open_end + 1..close]);
        }
        from = close + "</script".len();
    }
    blocks
}

fn parse_block(block: &str) -> Option<Value> {
    let mut text = block.trim();
    for (open, close) in [
        ("<!--", "-->"),
        ("//<![CDATA[", "//]]>"),
        ("<![CDATA[", "]]>"),
    ] {
        if let Some(inner) = text.strip_prefix(open) {
            text = inner.strip_suffix(close).unwrap_or(inner).trim();
        }
    }
    serde_json::from_str(text).ok().or_else(|| {
        // Raw line breaks inside strings are a common publishing mistake.
        serde_json::from_str(&text.replace(['\n', '\r', '\t'], " ")).ok()
    })
}

fn type_is(value: &Value, wanted: &str) -> bool {
    let matches =
        |name: &str| name.rsplit(['/', ':', '#']).next() == Some(wanted) || name == wanted;
    match value.get("@type") {
        Some(Value::String(name)) => matches(name),
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).any(matches),
        _ => false,
    }
}

fn find_recipe(value: &Value, depth: usize) -> Option<&Value> {
    if depth > 8 {
        return None;
    }
    match value {
        Value::Array(items) => items.iter().find_map(|item| find_recipe(item, depth + 1)),
        Value::Object(map) => {
            if type_is(value, "Recipe") {
                return Some(value);
            }
            map.values().find_map(|item| find_recipe(item, depth + 1))
        }
        _ => None,
    }
}

// ---- Normalising ----

fn normalise(recipe: &Value) -> Option<Extracted> {
    let field = |name: &str| recipe.get(name);
    let name = field("name").or_else(|| field("headline")).and_then(text)?;
    let mut ingredients = Vec::new();
    for value in [field("recipeIngredient"), field("ingredients")]
        .into_iter()
        .flatten()
    {
        for entry in texts_raw(value) {
            ingredients.extend(lines(&entry));
        }
    }
    let mut steps = Vec::new();
    if let Some(instructions) = field("recipeInstructions") {
        collect_steps(instructions, None, &mut steps, 0);
    }
    let (servings, yield_text) = field("recipeYield")
        .or_else(|| field("yield"))
        .map(recipe_yield)
        .unwrap_or_default();
    let prep = field("prepTime").and_then(minutes);
    let cook = field("cookTime").and_then(minutes);
    let total = field("totalTime").and_then(minutes).or(match (prep, cook) {
        (Some(prep), Some(cook)) => Some(prep + cook),
        _ => None,
    });
    let cuisines = field("recipeCuisine").map(list).unwrap_or_default();
    let categories = field("recipeCategory").map(list).unwrap_or_default();
    let mut tags: Vec<String> = Vec::new();
    for tag in cuisines
        .iter()
        .cloned()
        .chain(categories.iter().cloned())
        .chain(field("keywords").map(list).unwrap_or_default())
    {
        if tag.chars().count() <= 40
            && !tags.iter().any(|seen| seen.eq_ignore_ascii_case(&tag))
            && tags.len() < 30
        {
            tags.push(tag);
        }
    }
    Some(Extracted {
        name,
        description: field("description").and_then(text),
        source_name: field("publisher")
            .and_then(|publisher| publisher.get("name").or(Some(publisher)))
            .and_then(text),
        image: field("image").and_then(image),
        ingredients,
        steps,
        servings,
        yield_text,
        total_minutes: total,
        prep_minutes: prep,
        cook_minutes: cook,
        category: categories.into_iter().next(),
        cuisine: cuisines.into_iter().next(),
        tags,
        nutrition: field("nutrition").and_then(nutrition),
    })
}

/// Plain text: tags removed, entities decoded, whitespace collapsed.
pub fn clean(raw: &str) -> Option<String> {
    let text = decode_entities(&strip_tags(raw));
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Text lines, keeping the breaks that `<br>`, `<p>` and `<li>` make.
fn lines(raw: &str) -> Vec<String> {
    let mut marked = String::with_capacity(raw.len());
    let lower = raw.to_ascii_lowercase();
    let mut last = 0;
    for (at, _) in lower.match_indices('<') {
        let tag = &lower[at..];
        if ["<br", "<p", "</p", "<li", "</li", "<div", "</div"]
            .iter()
            .any(|prefix| tag.starts_with(prefix))
        {
            marked.push_str(&raw[last..at]);
            marked.push('\n');
            last = at;
        }
    }
    marked.push_str(&raw[last..]);
    strip_tags(&marked).lines().filter_map(clean).collect()
}

fn strip_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn decode_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest[1..]
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| {
                let name = &rest[1..=end];
                let c = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else if let Some(decimal) = name.strip_prefix('#') {
                    decimal.parse().ok().and_then(char::from_u32)
                } else {
                    Some(match name {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        "nbsp" => ' ',
                        "frac12" => '½',
                        "frac14" => '¼',
                        "frac34" => '¾',
                        "frac13" => '⅓',
                        "frac23" => '⅔',
                        "frac18" => '⅛',
                        "deg" => '°',
                        "ndash" => '–',
                        "mdash" => '—',
                        "lsquo" => '‘',
                        "rsquo" => '’',
                        "ldquo" => '“',
                        "rdquo" => '”',
                        "hellip" => '…',
                        "eacute" => 'é',
                        "egrave" => 'è',
                        "ntilde" => 'ñ',
                        "uuml" => 'ü',
                        "ouml" => 'ö',
                        "auml" => 'ä',
                        "times" => '×',
                        _ => return None,
                    })
                };
                c.map(|c| (c, end + 2))
            });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(raw) => clean(raw),
        Value::Number(number) => Some(number.to_string()),
        Value::Array(items) => items.iter().find_map(text),
        Value::Object(map) => ["name", "text", "@value"]
            .iter()
            .find_map(|key| map.get(*key).and_then(text)),
        _ => None,
    }
}

/// Raw strings (tags not yet removed), flattening arrays.
fn texts_raw(value: &Value) -> Vec<String> {
    match value {
        Value::String(raw) => vec![raw.clone()],
        Value::Number(number) => vec![number.to_string()],
        Value::Array(items) => items.iter().flat_map(texts_raw).collect(),
        Value::Object(_) => text(value).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// A list given as an array or as comma-separated text.
fn list(value: &Value) -> Vec<String> {
    texts_raw(value)
        .iter()
        .flat_map(|entry| entry.split(',').map(str::to_owned).collect::<Vec<_>>())
        .filter_map(|entry| clean(&entry))
        .collect()
}

fn collect_steps(value: &Value, section: Option<&str>, out: &mut Vec<Step>, depth: usize) {
    if depth > 6 || out.len() >= 200 {
        return;
    }
    let push = |out: &mut Vec<Step>, text: String, minutes: Option<u32>| {
        out.push(Step {
            text,
            minutes,
            section: section.map(str::to_owned),
        });
    };
    match value {
        Value::String(raw) => {
            for line in lines(raw) {
                push(out, line, None);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_steps(item, section, out, depth + 1);
            }
        }
        Value::Object(map) => {
            let children = map.get("itemListElement");
            if type_is(value, "HowToSection") || (children.is_some() && map.get("text").is_none()) {
                let name = map.get("name").and_then(text);
                if let Some(children) = children {
                    collect_steps(children, name.as_deref().or(section), out, depth + 1);
                }
                return;
            }
            let body = map
                .get("text")
                .or_else(|| map.get("description"))
                .or_else(|| map.get("name"))
                .and_then(|value| texts_raw(value).into_iter().next())
                .and_then(|raw| clean(&raw));
            if let Some(body) = body {
                let minutes = ["timeRequired", "performTime", "totalTime"]
                    .iter()
                    .find_map(|key| map.get(*key).and_then(minutes));
                push(out, body, minutes);
            }
        }
        _ => {}
    }
}

/// ISO-8601 durations (`PT1H30M`, `P0DT45M`, `PT1.5H`) or a plain number of minutes. Zero and
/// unreadable values are `None`.
pub fn minutes(value: &Value) -> Option<u32> {
    let minutes = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(raw) => iso_minutes(raw.trim())?,
        Value::Array(items) => return items.iter().find_map(minutes),
        _ => return None,
    };
    let rounded = minutes.round();
    (1.0..=60.0 * 24.0 * 60.0)
        .contains(&rounded)
        .then_some(rounded as u32)
}

fn iso_minutes(raw: &str) -> Option<f64> {
    let upper = raw.to_ascii_uppercase();
    let rest = upper.strip_prefix('P')?;
    if rest.is_empty() || rest == "T" {
        return None;
    }
    let mut seconds = 0.0;
    let mut in_time = false;
    let mut number = String::new();
    for c in rest.chars() {
        match c {
            'T' if number.is_empty() && !in_time => in_time = true,
            '0'..='9' | '.' | ',' => number.push(if c == ',' { '.' } else { c }),
            designator => {
                let amount: f64 = number.parse().ok()?;
                number.clear();
                seconds += amount
                    * match (in_time, designator) {
                        (false, 'W') => 604_800.0,
                        (false, 'D') => 86_400.0,
                        (true, 'H') => 3_600.0,
                        (true, 'M') => 60.0,
                        (true, 'S') => 1.0,
                        // Years and months have no fixed length.
                        _ => return None,
                    };
            }
        }
    }
    number.is_empty().then_some(seconds / 60.0)
}

/// `recipeYield` as servings (when it states people or servings) and as printed text.
pub fn recipe_yield(value: &Value) -> (Option<u32>, Option<String>) {
    let candidates: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let servings = candidates.iter().find_map(|candidate| match candidate {
        Value::Number(number) => number
            .as_f64()
            .filter(|n| n.fract() == 0.0 && (1.0..=1000.0).contains(n))
            .map(|n| n as u32),
        Value::String(raw) => servings_in(raw),
        _ => None,
    });
    let texts: Vec<String> = candidates.iter().filter_map(|value| text(value)).collect();
    let yield_text = texts
        .iter()
        .find(|text| text.parse::<f64>().is_err())
        .or(texts.first())
        .map(|text| text.chars().take(120).collect());
    (servings, yield_text)
}

fn servings_in(raw: &str) -> Option<u32> {
    let lower = clean(raw)?.to_lowercase();
    let mut rest = lower.as_str();
    for prefix in [
        "serves",
        "servings:",
        "servings",
        "serving:",
        "yield:",
        "yields:",
        "portions:",
    ] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after.trim_start();
            let (number, _) = leading_number(rest)?;
            return valid_servings(number);
        }
    }
    let (number, after) = leading_number(rest)?;
    let after = after
        .trim_start_matches(|c: char| c == '-' || c == '–' || c.is_ascii_digit() || c == ' ')
        .trim_start_matches("to ")
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
    let counted = after.is_empty()
        || ["serving", "people", "person", "portion"]
            .iter()
            .any(|word| after.starts_with(word));
    counted.then(|| valid_servings(number)).flatten()
}

fn leading_number(s: &str) -> Option<(f64, &str)> {
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    Some((s[..end].parse().ok()?, &s[end..]))
}

fn valid_servings(number: f64) -> Option<u32> {
    (number.fract() == 0.0 && (1.0..=1000.0).contains(&number)).then_some(number as u32)
}

fn image(value: &Value) -> Option<String> {
    match value {
        Value::String(url) => Some(url.trim().to_owned()).filter(|url| !url.is_empty()),
        Value::Array(items) => items.iter().find_map(image),
        Value::Object(map) => ["url", "contentUrl", "@id"]
            .iter()
            .find_map(|key| map.get(*key).and_then(image)),
        _ => None,
    }
}

/// A declared amount in the field's unit: `"320 kcal"`, `"12 g"`, `"450 mg"`, or a bare number
/// taken as the field's own unit (kcal, g or mg). Other units are `None`.
fn declared(value: Option<&Value>, unit: &str) -> Option<f64> {
    let raw = match value? {
        Value::Number(number) => return number.as_f64().filter(|n| *n >= 0.0),
        other => text(other)?.to_lowercase(),
    };
    let start = raw.find(|c: char| c.is_ascii_digit())?;
    let (number, rest) = leading_number(&raw[start..].replace(',', "."))
        .map(|(n, rest)| (n, rest.trim().to_owned()))?;
    let factor = match (unit, rest.split_whitespace().next().unwrap_or("")) {
        (_, "") => 1.0,
        ("kcal", "kcal" | "calories" | "calorie" | "cal") => 1.0,
        ("g", "g" | "grams" | "gram") => 1.0,
        ("g", "mg") => 0.001,
        ("mg", "mg" | "milligrams") => 1.0,
        ("mg", "g" | "grams") => 1000.0,
        _ => return None,
    };
    Some((number * factor * 1000.0).round() / 1000.0)
}

fn nutrition(value: &Value) -> Option<DeclaredNutrition> {
    let Value::Object(map) = value else {
        return None;
    };
    let get = |key: &str| map.get(key);
    let per_serving = Nutrients {
        kcal: declared(get("calories"), "kcal"),
        protein_g: declared(get("proteinContent"), "g"),
        carbs_g: declared(get("carbohydrateContent"), "g"),
        fat_g: declared(get("fatContent"), "g"),
        fiber_g: declared(get("fiberContent"), "g"),
        sugar_g: declared(get("sugarContent"), "g"),
        sodium_mg: declared(get("sodiumContent"), "mg"),
        saturated_fat_g: declared(get("saturatedFatContent"), "g"),
    };
    let serving_size = get("servingSize").and_then(text);
    (per_serving != Nutrients::default() || serving_size.is_some()).then_some(DeclaredNutrition {
        basis: DeclaredNutritionBasis::Page,
        serving_size,
        per_serving,
    })
}

// ---- Microdata ----

#[derive(Debug)]
enum Token {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
    },
    End(String),
    Text(String),
}

const VOID: [&str; 12] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "wbr",
];

fn tokenize(html: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            tokens.push(Token::Text(rest[..at].to_owned()));
        }
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').unwrap_or(after.len());
            tokens.push(Token::End(after[..end].trim().to_ascii_lowercase()));
            rest = after.get(end + 1..).unwrap_or("");
            continue;
        }
        let (name, attrs, after) = start_tag(&rest[1..]);
        if name.is_empty() {
            tokens.push(Token::Text("<".to_owned()));
            rest = &rest[1..];
            continue;
        }
        rest = after;
        if matches!(name.as_str(), "script" | "style" | "template") {
            let lower = rest.to_ascii_lowercase();
            rest = lower
                .find(&format!("</{name}"))
                .map_or("", |end| &rest[end..]);
            continue;
        }
        tokens.push(Token::Start { name, attrs });
    }
    if !rest.is_empty() {
        tokens.push(Token::Text(rest.to_owned()));
    }
    tokens
}

/// Parses `name attr="v" …>` and returns the rest after `>`.
fn start_tag(s: &str) -> (String, Vec<(String, String)>, &str) {
    let name_end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(s.len());
    let name = s[..name_end].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = &s[name_end..];
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return (name, attrs, rest);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (name, attrs, after);
        }
        let key_end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inner = &after[1..];
                    let end = inner.find(quote).unwrap_or(inner.len());
                    value = decode_entities(&inner[..end]);
                    rest = inner.get(end + 1..).unwrap_or("");
                }
                _ => {
                    let end = after
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(after.len());
                    value = decode_entities(&after[..end]);
                    rest = &after[end..];
                }
            }
        }
        if key.is_empty() {
            rest = rest.get(1..).unwrap_or("");
        } else {
            attrs.push((key, value));
        }
    }
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

/// The index of the end tag closing the element that starts at `start`.
fn element_end(tokens: &[Token], start: usize) -> usize {
    let Token::Start { name, .. } = &tokens[start] else {
        return start;
    };
    if VOID.contains(&name.as_str()) {
        return start;
    }
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(start + 1) {
        match token {
            Token::Start { name: other, .. } if other == name => depth += 1,
            Token::End(other) if other == name => {
                if depth == 0 {
                    return index;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    tokens.len()
}

fn inner_text(tokens: &[Token]) -> String {
    let mut out = String::new();
    for token in tokens {
        match token {
            Token::Text(text) => out.push_str(text),
            Token::Start { name, .. } | Token::End(name)
                if matches!(
                    name.as_str(),
                    "br" | "p" | "li" | "div" | "tr" | "ol" | "ul" | "h1" | "h2" | "h3" | "h4"
                ) =>
            {
                out.push('\n');
            }
            _ => out.push(' '),
        }
    }
    out
}

fn microdata(html: &str) -> Option<Value> {
    let tokens = tokenize(html);
    let start = tokens.iter().position(|token| {
        matches!(token, Token::Start { attrs, .. }
        if attr(attrs, "itemscope").is_some()
            && attr(attrs, "itemtype").is_some_and(|types| {
                types.split_whitespace().any(|t| t.rsplit('/').next() == Some("Recipe"))
            }))
    })?;
    let end = element_end(&tokens, start).min(tokens.len());
    let mut props: Vec<(String, String)> = Vec::new();
    for index in start + 1..end {
        let Token::Start { name, attrs } = &tokens[index] else {
            continue;
        };
        let Some(itemprop) = attr(attrs, "itemprop") else {
            continue;
        };
        let value = attr(attrs, "content")
            .or_else(|| match name.as_str() {
                "img" | "source" => attr(attrs, "src"),
                "a" | "link" => attr(attrs, "href"),
                "time" => attr(attrs, "datetime"),
                _ => None,
            })
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let close = element_end(&tokens, index).min(end);
                inner_text(&tokens[index + 1..close.max(index + 1)])
            });
        for prop in itemprop.split_whitespace() {
            props.push((prop.to_owned(), value.clone()));
        }
    }
    let all = |key: &str| -> Vec<Value> {
        props
            .iter()
            .filter(|(name, _)| name == key)
            .map(|(_, value)| Value::String(value.clone()))
            .collect()
    };
    let first = |key: &str| all(key).into_iter().next().unwrap_or(Value::Null);
    let mut recipe = Map::new();
    recipe.insert("@type".into(), "Recipe".into());
    for key in [
        "name",
        "recipeYield",
        "prepTime",
        "cookTime",
        "totalTime",
        "image",
        "keywords",
    ] {
        recipe.insert(key.into(), first(key));
    }
    for key in [
        "recipeIngredient",
        "ingredients",
        "recipeInstructions",
        "recipeCuisine",
        "recipeCategory",
    ] {
        recipe.insert(key.into(), Value::Array(all(key)));
    }
    let mut nutrition = Map::new();
    for key in [
        "calories",
        "proteinContent",
        "carbohydrateContent",
        "fatContent",
        "fiberContent",
        "sugarContent",
        "sodiumContent",
        "saturatedFatContent",
        "servingSize",
    ] {
        if let Value::String(value) = first(key) {
            nutrition.insert(key.into(), Value::String(value));
        }
    }
    recipe.insert("nutrition".into(), Value::Object(nutrition));
    Some(Value::Object(recipe))
}

fn meta_content(html: &str, property: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let head = &html[..lower.find("</head").unwrap_or(html.len())];
    tokenize(head).into_iter().find_map(|token| match token {
        Token::Start { name, attrs } if name == "meta" => {
            (attr(&attrs, "property") == Some(property) || attr(&attrs, "name") == Some(property))
                .then(|| attr(&attrs, "content").and_then(clean))
                .flatten()
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SIMPLE: &str = include_str!("../../tests/fixtures/recipes/simple.html");
    const GRAPH: &str = include_str!("../../tests/fixtures/recipes/graph.html");
    const SECTIONS: &str = include_str!("../../tests/fixtures/recipes/sections.html");
    const MICRODATA: &str = include_str!("../../tests/fixtures/recipes/microdata.html");
    const NONE: &str = include_str!("../../tests/fixtures/recipes/no-recipe.html");

    fn steps(extracted: &Extracted) -> Vec<(&str, Option<&str>, Option<u32>)> {
        extracted
            .steps
            .iter()
            .map(|step| (step.text.as_str(), step.section.as_deref(), step.minutes))
            .collect()
    }

    #[test]
    fn a_simple_json_ld_recipe() {
        let recipe = extract(SIMPLE).unwrap();
        assert_eq!(recipe.name, "Weeknight Tomato Lentil Soup");
        assert_eq!(recipe.source_name.as_deref(), Some("Test Kitchen Notes"));
        assert_eq!(recipe.image.as_deref(), Some("/images/lentil-soup.jpg"));
        assert_eq!(
            recipe.ingredients,
            [
                "1 cup red lentils",
                "2 tbsp olive oil",
                "1 onion, diced",
                "3 cloves garlic, minced",
                "1 (14 oz) can crushed tomatoes",
                "Salt & pepper, to taste"
            ]
        );
        assert_eq!(
            steps(&recipe),
            [
                ("Warm the oil and soften the onion.", None, None),
                (
                    "Add garlic, lentils, tomatoes and 4 cups water.",
                    None,
                    None
                ),
                ("Simmer until the lentils are soft.", None, None),
            ]
        );
        assert_eq!(recipe.servings, Some(4));
        assert_eq!(recipe.yield_text.as_deref(), Some("4 servings"));
        assert_eq!(
            (
                recipe.prep_minutes,
                recipe.cook_minutes,
                recipe.total_minutes
            ),
            (Some(10), Some(30), Some(40))
        );
        assert_eq!(recipe.cuisine.as_deref(), Some("Mediterranean"));
        assert_eq!(recipe.tags, ["Mediterranean", "Soup", "vegan", "weeknight"]);
        let nutrition = recipe.nutrition.unwrap();
        assert_eq!(nutrition.per_serving.kcal, Some(310.0));
        assert_eq!(nutrition.per_serving.protein_g, Some(15.0));
        assert_eq!(nutrition.per_serving.sodium_mg, Some(480.0));
        assert_eq!(nutrition.per_serving.fat_g, Some(0.5), "500 mg is 0.5 g");
        assert_eq!(
            nutrition.per_serving.fiber_g, None,
            "not declared stays missing"
        );
        assert_eq!(nutrition.serving_size.as_deref(), Some("1 bowl"));
    }

    #[test]
    fn a_recipe_inside_a_graph_with_an_image_object() {
        let recipe = extract(GRAPH).unwrap();
        assert_eq!(recipe.name, "Sheet-Pan Chickpeas");
        assert_eq!(
            recipe.image.as_deref(),
            Some("https://cdn.example.org/chickpeas-16x9.webp")
        );
        assert_eq!(recipe.source_name.as_deref(), Some("Example Pantry"));
        assert_eq!(recipe.servings, Some(2));
        assert_eq!(recipe.total_minutes, Some(90), "PT1H30M");
        assert_eq!(recipe.prep_minutes, None, "PT0M is no information");
        assert_eq!(recipe.ingredients.len(), 3);
        assert_eq!(
            steps(&recipe),
            [
                ("Heat the oven to 220 °C.", None, None),
                ("Toss the chickpeas with oil & spices.", None, Some(5)),
                ("Roast, shaking the pan once.", None, Some(25)),
            ]
        );
    }

    #[test]
    fn sections_and_nested_steps_are_flattened_in_order() {
        let recipe = extract(SECTIONS).unwrap();
        assert_eq!(
            steps(&recipe),
            [
                ("Whisk the flour, sugar and salt.", Some("Dough"), None),
                (
                    "Rub in the butter, then add cold water.",
                    Some("Dough"),
                    None
                ),
                ("Slice the apples.", Some("Filling"), None),
                ("Toss with sugar and cinnamon.", Some("Filling"), None),
                ("Bake until golden.", None, None),
            ]
        );
        assert_eq!(
            recipe.servings, None,
            "\"one 9-inch pie\" is not a serving count"
        );
        assert_eq!(recipe.yield_text.as_deref(), Some("1 9-inch pie"));
        assert_eq!(
            recipe.image.as_deref(),
            Some("https://img.example.net/pie-1.png")
        );
    }

    #[test]
    fn microdata_is_the_fallback() {
        let recipe = extract(MICRODATA).unwrap();
        assert_eq!(recipe.name, "Simple Cucumber Salad");
        assert_eq!(
            recipe.ingredients,
            ["2 cucumbers, sliced", "½ tsp salt", "1 tbsp rice vinegar"]
        );
        assert_eq!(
            steps(&recipe),
            [
                ("Salt the cucumbers and wait 10 minutes.", None, None),
                ("Drain, then dress with vinegar.", None, None),
            ]
        );
        assert_eq!(recipe.servings, Some(2));
        assert_eq!(recipe.total_minutes, Some(15));
        assert_eq!(recipe.image.as_deref(), Some("cucumber.jpg"));
        assert_eq!(recipe.nutrition.unwrap().per_serving.kcal, Some(40.0));
        assert_eq!(recipe.source_name.as_deref(), Some("Microdata Kitchen"));
    }

    #[test]
    fn pages_without_a_recipe_have_none() {
        assert_eq!(extract(NONE), None);
        assert_eq!(extract(""), None);
        assert_eq!(
            extract(r#"<script type="application/ld+json">{"@type":"Recipe"}</script>"#),
            None,
            "a recipe needs a name"
        );
    }

    #[test]
    fn durations() {
        for (raw, expected) in [
            ("PT1H30M", Some(90)),
            ("PT90M", Some(90)),
            ("P0DT0H45M", Some(45)),
            ("PT1.5H", Some(90)),
            ("pt20m", Some(20)),
            ("PT45S", Some(1)),
            ("PT1H0M30S", Some(61)),
            ("P1D", Some(1440)),
            ("PT0M", None),
            ("PT", None),
            ("P1M", None),
            ("30 minutes", None),
            ("", None),
        ] {
            assert_eq!(minutes(&json!(raw)), expected, "{raw}");
        }
        assert_eq!(minutes(&json!(25)), Some(25));
        assert_eq!(minutes(&json!(null)), None);
    }

    #[test]
    fn yields() {
        for (value, servings, text) in [
            (json!(4), Some(4), Some("4")),
            (json!("4"), Some(4), Some("4")),
            (json!("6 servings"), Some(6), Some("6 servings")),
            (json!("Serves 4-6"), Some(4), Some("Serves 4-6")),
            (json!("Servings: 8"), Some(8), Some("Servings: 8")),
            (json!("4 to 6 people"), Some(4), Some("4 to 6 people")),
            (json!(["4", "4 servings"]), Some(4), Some("4 servings")),
            (json!(["24 cookies"]), None, Some("24 cookies")),
            (json!("Makes 12 muffins"), None, Some("Makes 12 muffins")),
            (json!("one loaf"), None, Some("one loaf")),
            (json!(0), None, Some("0")),
        ] {
            let (found, found_text) = recipe_yield(&value);
            assert_eq!((found, found_text.as_deref()), (servings, text), "{value}");
        }
    }

    #[test]
    fn text_is_cleaned() {
        assert_eq!(
            clean("  <b>Mac &amp; cheese</b> &frac12; &#8211; &#x2019;s&nbsp;best ").as_deref(),
            Some("Mac & cheese ½ – ’s best")
        );
        assert_eq!(
            clean("AT&T &unknown; & more").as_deref(),
            Some("AT&T &unknown; & more")
        );
        assert_eq!(
            lines("<p>One.</p><p>Two<br>Three</p>\nFour"),
            ["One.", "Two", "Three", "Four"]
        );
    }
}
