use rand::seq::IteratorRandom;
use std::{fs, io::ErrorKind, path::Path};

pub(crate) fn expand(input: &str) -> String {
    let mut text = input.to_owned();
    while let Some(end) = text.find('}') {
        let Some(start) = text[..end].rfind('{') else {
            break;
        };
        let option = text[start + 1..end]
            .split('|')
            .choose(&mut rand::rng())
            .unwrap_or("")
            .to_owned();
        text.replace_range(start..=end, &option);
    }
    text
}

pub(super) fn from_profile(captions: &str, format: &str, job_count: usize) -> String {
    if format == "spintax" {
        return expand(captions);
    }
    let lines: Vec<_> = captions
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        lines[job_count % lines.len()].replace("###", "\n")
    }
}

pub(super) fn reel_folder(root:&Path,user:&str,first:&Path)->Option<String>{
    let name=first.file_stem()?.to_string_lossy().replace('_'," ");
    let mut dirs=Vec::new();
    if !user.is_empty() && Path::new(user).file_name().and_then(|n|n.to_str())==Some(user){
        let bare=user.trim_start_matches('@');
        for login in [user.to_owned(),bare.to_owned(),format!("@{bare}")]{dirs.push(root.join(login));}
    }
    dirs.push(root.to_owned());
    for dir in dirs{
        if let Ok(contents)=fs::read_to_string(dir.join("caption.txt")){
            if !contents.trim().is_empty(){return Some(expand(&contents.trim().replace("{filename}",&name)));}
        }
    }
    None
}

pub(super) fn from_folder(root: &Path, first: &Path) -> Result<Option<String>, String> {
    let filename = first
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .replace('_', " ");
    let parent = first.parent().unwrap_or(root);
    let mut dirs = vec![parent];
    if parent != root {
        dirs.push(root);
    }
    for dir in dirs {
        match fs::read_to_string(dir.join("caption.txt")) {
            Ok(text) if !text.trim().is_empty() => {
                return Ok(Some(expand(&text.replace("{filename}", &filename))))
            }
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_preserves_selected_line_and_spintax_whitespace() {
        assert_eq!(
            from_profile("one\n  \n  two  \nthree", "multiline", 4),
            "  two  "
        );
        assert_eq!(from_profile("###a###", "multiline", 9), "\na\n");
        assert_eq!(from_profile(" {a|b} ", "multiline", 0), " {a|b} ");
        assert_eq!(from_profile(" a###b\n{X|X} ", "spintax", 99), " a###b\nX ");
        assert_eq!(from_profile("привет 🌿\nзакат", "legacy", 5), "закат");
    }
}
