use rand::{seq::SliceRandom, Rng};

const EMOJI: [&str; 50] = [
    "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "🙃", "😉", "😋", "😛", "😝", "😜",
    "🤪", "😎", "🤩", "🥳", "😏", "🤗", "🤠", "😍", "😘", "😚", "😙", "😗", "🥰", "🤤", "😻", "😽",
    "💖", "💗", "💓", "💞", "💕", "💟", "❣️", "💌", "🌟", "✨", "💫", "🎉", "🎊", "🎁", "🎈", "🍾",
    "🥂", "🍻",
];

pub fn with_emoji(input: &str) -> String {
    let mut rng = rand::rng();
    let mut positions = vec![0, input.len()];
    positions.extend(
        input
            .char_indices()
            .filter(|(_, c)| c.is_whitespace() || c.is_ascii_punctuation())
            .map(|(i, c)| i + c.len_utf8()),
    );
    positions.sort_unstable();
    positions.dedup();
    positions.shuffle(&mut rng);
    let count = rng.random_range(1..=positions.len().min(3));
    positions.truncate(count);
    positions.sort_unstable();
    let mut output = String::with_capacity(input.len() + 24);
    let mut previous = 0;
    for index in positions {
        output.push_str(&input[previous..index]);
        if index > 0
            && index < input.len()
            && !input[..index].ends_with(char::is_whitespace)
            && !input[index..].starts_with(char::is_whitespace)
        {
            output.push(' ');
        }
        let first = rng.random_range(0..EMOJI.len());
        output.push_str(EMOJI[first]);
        if rng.random_bool(0.5) {
            let other = rng.random_range(0..EMOJI.len() - 1);
            output.push_str(EMOJI[if other >= first { other + 1 } else { other }]);
        }
        if index < input.len() && !input[index..].starts_with(char::is_whitespace) {
            output.push(' ');
        }
        previous = index;
    }
    output.push_str(&input[previous..]);
    output
}

pub fn expand_topic(line: &str) -> String {
    let mut value = line.trim().to_owned();
    while let Some(start) = value.find('{') {
        let Some(offset) = value[start + 1..].find('}') else {
            break;
        };
        let end = start + 1 + offset;
        let variants: Vec<_> = value[start + 1..end].split('|').collect();
        let selected = variants[rand::rng().random_range(0..variants.len())].to_string();
        value.replace_range(start..=end, &selected);
    }
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn lines(input: &str) -> Vec<&str> {
    input.split('\n').filter(|s| !s.trim().is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line_selection_preserves_nonempty_input_verbatim() {
        assert_eq!(
            lines(" A \r\n \t\n {one|two} \nB"),
            vec![" A \r", " {one|two} ", "B"]
        );
    }
}
