use crate::warmup::Platform;
use serde::Serialize;
use tauri::Url;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Link {
    pub(crate) url: String,
    pub(crate) post: String,
    pub(crate) comment: Option<String>,
}

pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

fn comment_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "comment" | "comment_id" | "commentid"
    )
}

pub(crate) fn parse(raw: &str, platform: Platform) -> Result<Link, &'static str> {
    let invalid = "Unsupported reference format";
    if platform == Platform::Threads && raw.len() >= 6 && identifier(raw) {
        return Ok(Link {
            url: format!("https://www.threads.com/t/{raw}/"),
            post: raw.into(),
            comment: None,
        });
    }
    let parsed = Url::parse(raw).map_err(|_| invalid)?;
    // A URL parser is allowed to remove dot segments and reinterpret slashes.
    // Retain the input's target semantics instead of silently opening a different path.
    let raw_authority_and_path = raw
        .split_once("://")
        .ok_or(invalid)?
        .1
        .split(['?', '#'])
        .next()
        .ok_or(invalid)?;
    let raw_path = raw_authority_and_path
        .find('/')
        .map(|start| &raw_authority_and_path[start..])
        .unwrap_or("/");
    if raw_path != parsed.path() || raw_authority_and_path.contains('\\') {
        return Err(invalid);
    }
    if !matches!(parsed.scheme(), "https" | "http")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return Err(invalid);
    }
    let host = parsed.host_str().ok_or(invalid)?;
    let correct = match platform {
        Platform::Instagram => matches!(
            host,
            "instagram.com" | "www.instagram.com" | "m.instagram.com"
        ),
        Platform::Threads => matches!(
            host,
            "threads.net" | "www.threads.net" | "threads.com" | "www.threads.com"
        ),
    };
    if !correct {
        return Err("The link refers to another platform");
    }
    let path: Vec<_> = parsed.path().split('/').skip(1).collect();
    let (base, post_index) = match (platform, path.as_slice()) {
        (Platform::Instagram, ["p" | "reel" | "reels" | "tv", _, ..]) => (1, 1),
        (Platform::Threads, [author, "post", _, ..])
            if author.starts_with('@')
                && !author[1..].is_empty()
                && author[1..]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.".contains(&b)) =>
        {
            (2, 2)
        }
        (Platform::Threads, ["t", _, ..]) => (1, 1),
        _ => return Err(invalid),
    };
    let post = path[post_index];
    if !identifier(post) {
        return Err(invalid);
    }
    let mut comment = None::<String>;
    let mut accept = |value: &str| {
        if !identifier(value) || comment.as_deref().is_some_and(|old| old != value) {
            return Err("The address of the comment is missing or contradicts the link");
        }
        comment = Some(value.to_owned());
        Ok(())
    };
    match &path[base + 1..] {
        [] | [""] => {}
        ["comment" | "comments", value] | ["comment" | "comments", value, ""] => accept(value)?,
        _ => return Err(invalid),
    }
    for (key, value) in parsed.query_pairs() {
        if comment_key(&key) {
            accept(&value)?;
        } else if key.to_ascii_lowercase().contains("comment") {
            return Err("The link contains an unsupported comment address");
        }
    }
    if let Some(fragment) = parsed.fragment() {
        // An encoded or unsupported comment reference must never become the top-comment mode.
        let encoded = fragment
            .replace('+', "%2B")
            .replace('&', "%26")
            .replace('#', "%23");
        let query =
            Url::parse(&format!("https://url.invalid/?fragment={encoded}")).map_err(|_| invalid)?;
        let fragment = query.query_pairs().next().ok_or(invalid)?.1;
        let lower = fragment.to_ascii_lowercase();
        if lower.starts_with("comment") {
            let Some((key, value)) = fragment.split_once(['=', '-', '/', ':']) else {
                return Err(invalid);
            };
            if !comment_key(key) {
                return Err(invalid);
            }
            accept(value)?;
        } else if lower.contains("comment") {
            return Err(invalid);
        }
    }
    let prefix = path[..base].join("/");
    let prefix = if platform == Platform::Threads {
        "t".into()
    } else if prefix == "reels" {
        "reel".into()
    } else {
        prefix
    };
    let host = match platform {
        Platform::Instagram => "www.instagram.com",
        Platform::Threads => "www.threads.com",
    };
    let mut url = format!("https://{host}/{prefix}/{post}/");
    if let Some(comment) = &comment {
        url.push_str("?comment_id=");
        url.push_str(comment);
    }
    Ok(Link {
        url,
        post: post.into(),
        comment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_tracking_is_stripped_but_comment_is_never_downgraded() {
        let threads = Platform::Threads;
        let ig = Platform::Instagram;
        assert_eq!(
            parse(
                "https://threads.net/@alice/post/Ab_9/?igsh=sample#share",
                threads
            )
            .unwrap()
            .url,
            "https://www.threads.com/t/Ab_9/"
        );
        let path = parse(
            "https://www.instagram.com/reel/Ab_9/comment/123/?igsh=sample",
            ig,
        )
        .unwrap();
        assert_eq!(
            path,
            parse(
                "https://instagram.com/reel/Ab_9/?comment_id=123#comment-123",
                ig
            )
            .unwrap()
        );
        assert_eq!(path.comment.as_deref(), Some("123"));
        for bad in [
            "https://instagram.com/reel/Ab_9/comment/123/?comment_id=321",
            "https://instagram.com/reel/Ab_9/?comment_id=",
            "https://instagram.com/reel/Ab_9/#comment",
            "https://instagram.com/reel/Ab_9/?highlighted_comment=123",
            "https://instagram.com.example.test/p/Ab_9/",
            "https://instagram.com/p/Ab_9/comment/123/../..",
            "https://instagram.com/p/Ab_9/comment/123/%2e%2e/%2e%2e",
            "https://threads.com/t/Ab_9/comment/123/../..",
        ] {
            assert!(parse(bad, ig).is_err(), "{bad}");
        }
    }
}
