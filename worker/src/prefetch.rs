use super::*;

const PAGE_WINDOWS: usize = 8;
const DEDUPE_SECONDS: u64 = 120;
const PREFETCH_V: &str = "v1";
const EP_COLS: &str = "epizod_number,\
url_360p,q360_vd_chunks,q360_vd_msgs,url_480p,q480_vd_chunks,q480_vd_msgs,\
url_720p,q720_vd_chunks,q720_vd_msgs,url_1080p,q1080_vd_chunks,q1080_vd_msgs";

#[derive(Debug, Clone, PartialEq, Eq)]
struct EpisodeFile {
    anime_id: i64,
    season_id: i64,
    epizod_id: i64,
    quality: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    name: String,
    windows: u64,
}

fn parse_episode_file(name: &str) -> Option<EpisodeFile> {
    if !tg_safe_name(name) {
        return None;
    }
    let stem = name.strip_prefix("ep_")?.strip_suffix(".mp4")?;
    let parts: Vec<&str> = stem.split('_').collect();
    if parts.len() != 5
        || !parts[..3].iter().all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        || parts[4].is_empty()
        || !parts[4].bytes().all(|b| b.is_ascii_digit())
        || !QUALITIES.contains(&parts[3])
    {
        return None;
    }
    Some(EpisodeFile {
        anime_id: parts[0].parse().ok()?,
        season_id: parts[1].parse().ok()?,
        epizod_id: parts[2].parse().ok()?,
        quality: parts[3].to_string(),
    })
}

fn target_from_row(row: &Value, quality: &str, expected: Option<&str>) -> Option<Target> {
    let name = row[format!("url_{quality}").as_str()].as_str().unwrap_or("").to_string();
    if name.is_empty() {
        return None;
    }
    if let Some(want) = expected {
        if name != want {
            return None;
        }
    }
    let short = quality.strip_suffix('p')?;
    let chunks = jint(row, &format!("q{short}_vd_chunks"));
    let msgs = row[format!("q{short}_vd_msgs").as_str()].as_str().unwrap_or("");
    if chunks <= 0 || msgs.is_empty() {
        return None;
    }
    Some(Target { name, windows: chunks as u64 })
}

async fn load_targets(env: &Env, file: &EpisodeFile, name: &str, uid: i64, admin: bool) -> Result<Vec<Target>> {
    if uid <= 0 {
        return Ok(Vec::new());
    }
    let current = turso_exec(
        env,
        &format!(
            "SELECT {EP_COLS} FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=? LIMIT 1"
        ),
        vec![
            TursoArg::int(file.anime_id),
            TursoArg::int(file.season_id),
            TursoArg::int(file.epizod_id),
        ],
    )
    .await?;
    let Some(current) = first_row(&current) else {
        return Ok(Vec::new());
    };
    let Some(current_target) = target_from_row(&current, &file.quality, Some(name)) else {
        return Ok(Vec::new());
    };
    let number = jint(&current, "epizod_number");
    let next = turso_exec(
        env,
        &format!(
            "SELECT {EP_COLS} FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number>? \
             ORDER BY epizod_number ASC, epizod_id ASC LIMIT 1"
        ),
        vec![
            TursoArg::int(file.anime_id),
            TursoArg::int(file.season_id),
            TursoArg::int(number),
        ],
    )
    .await?;
    let mut targets = vec![current_target];
    if let Some(row) = first_row(&next) {
        if let Some(target) = target_from_row(&row, &file.quality, None) {
            if target.name != targets[0].name {
                targets.push(target);
            }
        }
    }
    let user = if admin {
        json!({"id": uid, "telegram_id": ADMIN_TELEGRAM_ID})
    } else {
        json!({"id": uid})
    };
    let names: Vec<String> = targets.iter().map(|target| target.name.clone()).collect();
    let access = paid_episode_access(env, &user, &names, None).await;
    targets.retain(|target| !access.denied.contains(&target.name));
    Ok(targets)
}

fn page(targets: &[Target], offset: usize) -> (Vec<(String, u64)>, Option<usize>) {
    let all: Vec<(String, u64)> = targets
        .iter()
        .flat_map(|target| {
            (0..target.windows).map({
                let name = target.name.clone();
                move |window| (name.clone(), window)
            })
        })
        .collect();
    let start = offset.min(all.len());
    let end = (start + PAGE_WINDOWS).min(all.len());
    let next = if end < all.len() { Some(end) } else { None };
    (all[start..end].to_vec(), next)
}

fn origin(env: &Env) -> String {
    let configured = tg_secret(env, "WORKER_ORIGIN");
    if configured.starts_with("https://") {
        configured.trim_end_matches('/').to_string()
    } else {
        "https://arumediatv.uzcom.workers.dev".to_string()
    }
}

fn internal_request(env: &Env, query: &str) -> Option<Request> {
    let token = tg_secret(env, "ENCODE_TOKEN");
    if token.len() < 16 {
        return None;
    }
    let mut headers = Headers::new();
    headers.set("X-Encode-Token", &token).ok()?;
    let url = format!("{}/api/vd/prefetch?{}", origin(env), query);
    Request::new_with_init(
        &url,
        RequestInit::new().with_method(Method::Post).with_headers(headers),
    )
    .ok()
}

fn coordinator_query(name: &str, offset: usize, uid: i64, admin: bool) -> String {
    format!("name={name}&offset={offset}&uid={uid}&admin={}", if admin { 1 } else { 0 })
}

pub(crate) fn schedule(env: &Env, ctx: &Context, name: &str, uid: i64, admin: bool) {
    if parse_episode_file(name).is_none() {
        return;
    }
    let Some(req) = internal_request(env, &coordinator_query(name, 0, uid, admin)) else {
        return;
    };
    ctx.wait_until(async move {
        let _ = Fetch::Request(req).send().await;
    });
}

async fn seen(key: &str) -> bool {
    let Ok(req) = Request::new(&cache_key_url("vd~prefetch", key), Method::Get) else {
        return false;
    };
    matches!(Cache::default().get(&req, false).await, Ok(Some(_)))
}

async fn mark(key: &str) {
    if let (Ok(req), Ok(mut resp)) = (
        Request::new(&cache_key_url("vd~prefetch", key), Method::Get),
        Response::ok("1"),
    ) {
        let _ = resp
            .headers_mut()
            .set("Cache-Control", &format!("public, max-age={DEDUPE_SECONDS}"));
        let _ = Cache::default().put(&req, resp).await;
    }
}

pub(crate) async fn route(req: Request, env: &Env, ctx: &Context) -> Result<Response> {
    let url = req.url()?;
    let name = url
        .query_pairs()
        .find(|(key, _)| key == "name")
        .map(|(_, value)| value.to_string())
        .unwrap_or_default();
    let Some(file) = parse_episode_file(&name) else {
        return json_resp(&json!({"error": "fayl"}), 400);
    };
    if let Some((_, raw)) = url.query_pairs().find(|(key, _)| key == "w") {
        let Ok(window) = raw.parse::<u64>() else {
            return json_resp(&json!({"error": "oyna"}), 400);
        };
        return vd::warm(env, &name, window, false).await;
    }
    let uid = url
        .query_pairs()
        .find(|(key, _)| key == "uid")
        .and_then(|(_, value)| value.parse::<i64>().ok())
        .unwrap_or(0);
    let admin = url.query_pairs().any(|(key, value)| key == "admin" && value == "1");
    let offset = url
        .query_pairs()
        .find(|(key, _)| key == "offset")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let marker = format!("{PREFETCH_V}-{uid}-{name}-{offset}");
    if seen(&marker).await {
        return ok(json!({"ok": true, "duplicate": true}));
    }
    mark(&marker).await;
    let targets = load_targets(env, &file, &name, uid, admin).await?;
    let (jobs, next) = page(&targets, offset);
    let mut completed = 0usize;
    let mut failure: Option<String> = None;
    for (target, window) in jobs {
        let Some(request) = internal_request(env, &format!("name={target}&w={window}")) else {
            failure = Some("internal".to_string());
            break;
        };
        match Fetch::Request(request).send().await {
            Ok(mut response) if response.status_code() == 200 => {
                let body = response.json::<Value>().await.unwrap_or(json!({}));
                let status = body["status"].as_str().unwrap_or("").to_string();
                if status == "cached" || status == "warmed" {
                    completed += 1;
                } else {
                    failure = Some(if status.is_empty() { "warm".to_string() } else { status });
                    break;
                }
            }
            Ok(response) => {
                failure = Some(format!("HTTP {}", response.status_code()));
                break;
            }
            Err(_) => {
                failure = Some("fetch".to_string());
                break;
            }
        }
    }
    let next = if failure.is_none() { next } else { None };
    if let Some(next_offset) = next {
        if let Some(request) = internal_request(env, &coordinator_query(&name, next_offset, uid, admin)) {
            ctx.wait_until(async move {
                let _ = Fetch::Request(request).send().await;
            });
        }
    }
    let mut body = json!({
        "ok": failure.is_none(),
        "processed": completed,
        "next_offset": next,
    });
    if let Some(error) = failure {
        body["error"] = json!(error.chars().take(160).collect::<String>());
    }
    ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_episode_filename() {
        assert_eq!(
            parse_episode_file("ep_5_1_1590_1080p_339.mp4"),
            Some(EpisodeFile {
                anime_id: 5,
                season_id: 1,
                epizod_id: 1590,
                quality: "1080p".to_string(),
            })
        );
    }

    #[test]
    fn rejects_invalid_episode_filename() {
        assert!(parse_episode_file("ep_5_1_1590_1440p_339.mp4").is_none());
        assert!(parse_episode_file("ep_5_1_1590_1080p_339_f.mp4").is_none());
        assert!(parse_episode_file("orig_5.mp4").is_none());
    }

    #[test]
    fn target_requires_ready_chunks_and_matching_name() {
        let row = json!({
            "url_1080p": "ep_5_1_1590_1080p_339.mp4",
            "q1080_vd_chunks": 8,
            "q1080_vd_msgs": "1,2,3,4,5,6,7,8"
        });
        assert_eq!(
            target_from_row(&row, "1080p", Some("ep_5_1_1590_1080p_339.mp4")),
            Some(Target {
                name: "ep_5_1_1590_1080p_339.mp4".to_string(),
                windows: 8,
            })
        );
        assert!(target_from_row(&row, "1080p", Some("ep_5_1_1590_1080p_340.mp4")).is_none());
        assert!(target_from_row(&row, "720p", None).is_none());
    }

    #[test]
    fn coordinator_query_keeps_access_context() {
        assert_eq!(
            coordinator_query("ep_5_1_1590_1080p_339.mp4", 24, 7, true),
            "name=ep_5_1_1590_1080p_339.mp4&offset=24&uid=7&admin=1"
        );
    }

    #[test]
    fn page_chains_without_exceeding_window_budget() {
        let targets = vec![
            Target { name: "a.mp4".to_string(), windows: 20 },
            Target { name: "b.mp4".to_string(), windows: 20 },
        ];
        let (first, next) = page(&targets, 0);
        assert_eq!(first.len(), PAGE_WINDOWS);
        assert_eq!(next, Some(PAGE_WINDOWS));
        assert_eq!(first[0], ("a.mp4".to_string(), 0));
        let mut offset = PAGE_WINDOWS;
        let mut total = first.len();
        loop {
            let (jobs, next) = page(&targets, offset);
            total += jobs.len();
            match next {
                Some(value) => offset = value,
                None => break,
            }
        }
        assert_eq!(total, 40);
    }
}
