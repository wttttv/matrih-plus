use serde_json::{json, Value};
use std::collections::HashSet;

fn normalized(raw: &str) -> String {
    raw.replace("###", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn warn(warnings: &mut Vec<(&'static str, usize)>, code: &'static str) {
    if let Some((_, n)) = warnings.iter_mut().find(|(name, _)| *name == code) {
        *n += 1;
    } else {
        warnings.push((code, 1));
    }
}

fn trim_tags(text: &str, max_tags: usize, warnings: &mut Vec<(&'static str, usize)>) -> String {
    let mut tags = 0;
    let mut removed = false;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let mut output = String::new();
        let mut whitespace = String::new();
        for token in line.split_inclusive(char::is_whitespace) {
            let word = token.trim_end();
            if word.starts_with('#') && word.chars().count() > 1 {
                tags += 1;
            }
            if !word.is_empty() {
                if word.starts_with('#') && word.chars().count() > 1 && tags > max_tags {
                    removed = true;
                } else {
                    output += &whitespace;
                    output += word;
                }
                whitespace.clear();
            }
            whitespace += &token[word.len()..];
        }
        lines.push(output);
    }
    if removed {
        warn(warnings, "extra_hashtags");
    }
    lines.join("\n")
}

fn line_breaks(raw: &str) -> String {
    let separated = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("###", "\n")
        .replace(['{', '}'], "");
    separated
        .split('\n')
        .map(|line| {
            let mut previous_hash = false;
            let collapsed: String = line
                .chars()
                .filter(|&c| {
                    let keep = c != '#' || !previous_hash;
                    previous_hash = c == '#';
                    keep
                })
                .collect();
            let trimmed = collapsed.trim_end();
            trimmed
                .strip_suffix('#')
                .unwrap_or(trimmed)
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn expansion_length(template: &str) -> usize {
    let mut rest = template;
    let mut size = 0;
    while let Some((fixed, options)) = rest.split_once('{') {
        size += fixed.encode_utf16().count();
        let Some((variants, tail)) = options.split_once('}') else {
            return size + 1 + options.encode_utf16().count();
        };
        size += variants
            .split('|')
            .map(|s| s.encode_utf16().count())
            .max()
            .unwrap_or(0);
        rest = tail;
    }
    size + rest.encode_utf16().count()
}

fn template(parts: &[Value]) -> String {
    let mut output = String::new();
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c as u32, 0x400..=0x52f);
    let mut previous_word = false;
    for part in parts {
        let (piece, starts, ends) = if let Some(text) = part.as_str() {
            let piece = text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace("###", "\n")
                .replace(['{', '}'], "");
            let starts = piece.chars().next().is_some_and(word);
            let ends = piece.chars().last().is_some_and(word);
            (piece, starts, ends)
        } else if let Some(options) = part.as_array() {
            let mut seen = HashSet::new();
            let options: Vec<_> = options
                .iter()
                .filter_map(Value::as_str)
                .map(|s| {
                    s.replace(['{', '}', '|'], "")
                        .replace("###", " ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
                .collect();
            let Some(first) = options.first() else {
                continue;
            };
            let starts = first.chars().next().is_some_and(word);
            let ends = options
                .last()
                .and_then(|s| s.chars().last())
                .is_some_and(word);
            let piece = if options.len() == 1 {
                first.clone()
            } else {
                format!("{{{}}}", options.join("|"))
            };
            (piece, starts, ends)
        } else {
            continue;
        };
        if piece.is_empty() {
            continue;
        }
        if previous_word && starts {
            output.push(' ');
        }
        output += &piece;
        previous_word = ends;
    }
    output
        .trim()
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
pub fn parse(answer: &str, field: &str, existing: &str, count: usize) -> Result<Value, String> {
    parse_for("instagram", answer, field, existing, count)
}
pub fn parse_for(
    platform: &str,
    answer: &str,
    field: &str,
    existing: &str,
    count: usize,
) -> Result<Value, String> {
    let (limit, max_tags) = if platform == "threads" {
        (500, 1)
    } else {
        (2200, 5)
    };
    let raw = answer
        .find('{')
        .zip(answer.rfind('}'))
        .filter(|(a, b)| a <= b)
        .map(|(a, b)| &answer[a..=b])
        .ok_or("Incorrect response format")?;
    let parsed: Value = serde_json::from_str(raw).map_err(|_| "Incorrect response format")?;
    let mut warnings = Vec::new();
    let mut items = Vec::new();
    if field == "caption_spintax" {
        let item = template(
            parsed["parts"]
                .as_array()
                .ok_or("Incorrect template format")?,
        );
        if expansion_length(&item) > limit {
            warn(&mut warnings, "template_too_long");
        }
        if !item.is_empty() {
            items.push(item);
        }
    } else {
        let mut seen: HashSet<_> = existing.lines().map(normalized).collect();
        for raw in parsed["items"]
            .as_array()
            .ok_or("Incorrect format of options")?
            .iter()
            .filter_map(Value::as_str)
        {
            let line = line_breaks(crate::warmup::compose::strip_prefix(raw));
            let item = trim_tags(line.trim(), max_tags, &mut warnings);
            if item.is_empty() {
                warn(&mut warnings, "invalid");
                continue;
            }
            if item.encode_utf16().count() > limit {
                warn(&mut warnings, "too_long");
                continue;
            }
            let item = item.replace('\n', "###");
            if !seen.insert(normalized(&item)) {
                warn(&mut warnings, "duplicate");
                continue;
            }
            items.push(item);
            if items.len() >= count {
                break;
            }
        }
    }
    if items.is_empty() {
        return Err("The assistant did not return suitable options".into());
    }
    let warnings: Vec<_> = warnings
        .into_iter()
        .map(|(code, count)| json!({ "code":code,"count":count }))
        .collect();
    Ok(
        json!({"shape":if field=="caption_spintax" {"spintax"}else{"items"},"items":items,"warnings":warnings}),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn instagram_caption_examples() {
        let vectors = std::env::var_os("MATRIH_FEED_CAPTION_VECTORS")
            .map(|file| std::fs::read_to_string(file).unwrap());
        let data: serde_json::Value = serde_json::from_str(
            vectors
                .as_deref()
                .unwrap_or(include_str!("../../../tests/fixtures/feed-compose.json")),
        )
        .unwrap();
        let rows = data.get("cases").unwrap_or(&data);
        let mut errors = vec![];
        for row in rows.as_array().unwrap() {
            if !row["field"].as_str().unwrap().starts_with("caption_") {
                continue;
            }
            let result = super::parse(
                row["content"].as_str().unwrap(),
                row["field"].as_str().unwrap(),
                row["existing"].as_str().unwrap_or(""),
                row["effective_count"].as_u64().unwrap_or(10) as usize,
            );
            let matches = match result {
                Ok(value) => {
                    let same = value["items"] == row["expected"]["items"]
                        && value["warnings"] == row["expected"]["warnings"];
                    if !same {
                        eprintln!(
                            "{} actual {} expected {}",
                            row["case"], value, row["expected"]
                        );
                    }
                    same
                }
                Err(_) => row["expected"]["error_class"].is_string(),
            };
            if !matches {
                errors.push(format!("{}: {}", row["field"], row["case"]));
            }
        }
        assert!(errors.is_empty(), "{}", errors.join(", "));
    }
}
