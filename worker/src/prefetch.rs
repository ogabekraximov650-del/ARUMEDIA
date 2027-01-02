use super::*;

fn valid_episode_name(name: &str) -> bool {
    if !tg_safe_name(name) {
        return false;
    }
    let Some(stem) = name.strip_prefix("ep_").and_then(|v| v.strip_suffix(".mp4")) else {
        return false;
    };
    let parts: Vec<&str> = stem.split('_').collect();
    parts.len() == 5
        && parts[..3].iter().all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        && !parts[4].is_empty()
        && parts[4].bytes().all(|b| b.is_ascii_digit())
        && QUALITIES.contains(&parts[3])
}

pub(crate) async fn route(req: Request, env: &Env, _ctx: &Context) -> Result<Response> {
    let url = req.url()?;
    let name = url
        .query_pairs()
        .find(|(key, _)| key == "name")
        .map(|(_, value)| value.to_string())
        .unwrap_or_default();
    if !valid_episode_name(&name) {
        return json_resp(&json!({"error": "fayl"}), 400);
    }
    let Some(window) = url
        .query_pairs()
        .find(|(key, _)| key == "w")
        .and_then(|(_, value)| value.parse::<u64>().ok())
    else {
        return json_resp(&json!({"error": "oyna"}), 400);
    };
    vd::warm(env, &name, window, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_episode_filename() {
        assert!(valid_episode_name("ep_5_1_1590_1080p_339.mp4"));
        assert!(!valid_episode_name("ep_5_1_1590_1440p_339.mp4"));
        assert!(!valid_episode_name("ep_5_1_1590_1080p_339_f.mp4"));
        assert!(!valid_episode_name("orig_5.mp4"));
        assert!(!valid_episode_name("../ep_5_1_1590_1080p_339.mp4"));
    }
}
