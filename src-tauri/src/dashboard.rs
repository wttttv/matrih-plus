use crate::materials::library;
use chrono::{Days, Local, NaiveDateTime, TimeZone};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::BTreeMap;
use tauri::AppHandle;

#[derive(Default, Serialize)]
pub(crate) struct Metrics {
    posts: i64,
    browse_videos: i64,
    likes: i64,
    follows: i64,
    comments: i64,
    favorites: i64,
    warmup_seconds: i64,
}

#[derive(Serialize)]
struct Day {
    date: String,
    #[serde(flatten)]
    metrics: Metrics,
}

#[derive(Serialize)]
pub(crate) struct Statistics {
    totals: Metrics,
    daily: Vec<Day>,
}

fn statistics(
    db: &mut Connection,
    range: &str,
    platform: Option<&str>,
    now: &str,
) -> Result<Statistics, String> {
    let offset = match range {
        "today" => Some(0),
        "7d" => Some(6),
        "30d" => Some(29),
        "all" => None,
        _ => return Err(format!("invalid range: {range}")),
    };
    let (activity_start, task_start) = if let Some(days) = offset {
        let format = "%Y-%m-%d %H:%M:%S";
        let today = NaiveDateTime::parse_from_str(now, format)
            .map_err(|e| e.to_string())?
            .and_utc()
            .with_timezone(&Local)
            .date_naive();
        let date = today
            .checked_sub_days(Days::new(days))
            .ok_or("failed to resolve local range start")?;
        let midnight = date.and_hms_opt(0, 0, 0).unwrap();
        let resolved = Local
            .from_local_datetime(&midnight)
            .earliest()
            .or_else(|| {
                Local
                    .from_local_datetime(&date.and_hms_opt(1, 0, 0).unwrap())
                    .earliest()
            })
            .ok_or("failed to resolve local range start")?;
        (
            Some(resolved.naive_utc().format(format).to_string()),
            Some(midnight.format(format).to_string()),
        )
    } else {
        (None, None)
    };
    let platform = platform.filter(|p| !p.is_empty() && *p != "all");
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut days = BTreeMap::<String, Metrics>::new();
    let activity = "WITH events AS (
        SELECT CASE typeof(created_at) WHEN 'integer' THEN datetime(created_at,'unixepoch') ELSE created_at END AS stamp,
               action_type,action_data FROM activity_log WHERE status='success' AND (?1 IS NULL OR platform=?1))
        SELECT date(stamp,'localtime'),SUM(action_type='browse_video'),SUM(action_type='like'),
               SUM(action_type IN ('follow','follow_suggested')),SUM(action_type='comment'),SUM(action_type='favorite'),
               COALESCE(SUM(CASE WHEN action_type='browse_video' AND json_valid(action_data)
                                 THEN COALESCE(json_extract(action_data,'$.duration'),0) ELSE 0 END),0)
        FROM events WHERE ?2 IS NULL OR stamp>=?2 GROUP BY 1 ORDER BY 1";
    let posts = "WITH completed AS (
        SELECT CASE WHEN m.initial_end=1 THEN datetime(m.created,'unixepoch')
                    WHEN typeof(t.finished)='text' THEN t.finished ELSE datetime(t.finished,'unixepoch','localtime') END AS ended
        FROM task_rows t LEFT JOIN task_metadata m ON m.task=t.id
        WHERE t.script='post' AND t.status=2 AND (?1 IS NULL OR t.platform=?1))
        SELECT date(ended),COUNT(*) FROM completed WHERE ended<>'' AND
               (?2 IS NULL OR ended>=?2) GROUP BY 1 ORDER BY 1";
    let mut stmt = tx.prepare(activity).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![platform, activity_start], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Metrics {
                    browse_videos: r.get(1)?,
                    likes: r.get(2)?,
                    follows: r.get(3)?,
                    comments: r.get(4)?,
                    favorites: r.get(5)?,
                    warmup_seconds: r.get::<_, f64>(6)? as i64,
                    posts: 0,
                },
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (date, metrics) = row.map_err(|e| e.to_string())?;
        days.insert(date, metrics);
    }
    let mut stmt = tx.prepare(posts).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![platform, task_start], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (date, count) = row.map_err(|e| e.to_string())?;
        days.entry(date).or_default().posts = count;
    }
    let mut totals = Metrics::default();
    let daily = days
        .into_iter()
        .map(|(date, m)| {
            totals.posts += m.posts;
            totals.browse_videos += m.browse_videos;
            totals.likes += m.likes;
            totals.follows += m.follows;
            totals.comments += m.comments;
            totals.favorites += m.favorites;
            totals.warmup_seconds = totals.warmup_seconds.wrapping_add(m.warmup_seconds);
            Day { date, metrics: m }
        })
        .collect();
    Ok(Statistics { totals, daily })
}

#[tauri::command]
pub(crate) async fn get_dashboard_stats(
    app: AppHandle,
    range: String,
    platform: Option<String>,
) -> Result<Statistics, String> {
    library(app, move |lib| {
        // A first navigation can race queue startup on a new profile.
        let ready: bool = lib.db.query_row(
            "SELECT COUNT(*)=3 FROM sqlite_schema WHERE name IN ('task_rows','activity_log','task_metadata')",
            [],
            |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if !ready {
            crate::warmup::queue::initialize(&lib.db)?;
        }
        // Pin the clock across the two queries, including refreshes made at midnight.
        let now: String = lib
            .db
            .query_row("SELECT datetime('now')", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        statistics(&mut lib.db, &range, platform.as_deref(), &now)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_sources_keep_separate_dates_filters_and_lifetimes() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch(r#"
            INSERT INTO warmup_tasks(serial,config,due,state) VALUES('A','{"script":"post","platform":"threads"}',0,'completed');
            UPDATE warmup_tasks SET finished='2026-01-05 23:59:59' WHERE id=1;
            INSERT INTO activity_log(serial,platform,action_type,status,created_at,action_data) VALUES
            ('A','threads','post','success',unixepoch('2026-01-06 01:00','utc'),NULL),
            ('A','threads','browse_video','success',unixepoch('2026-01-06 12:00','utc'),'{"duration":"2.8"}'),
            ('A','threads','browse_video','success',unixepoch('2026-01-06 12:00','utc'),'{"duration":1.7}'),
            ('A','threads','browse_video','success',unixepoch('2026-01-06 12:00','utc'),'{'),
            ('A','threads','browse_video','failed',unixepoch('2026-01-06 12:00','utc'),'{"duration":50}'),
            ('A','instagram','follow_suggested','success',unixepoch('2026-01-07 01:00','utc'),NULL);
        "#).unwrap();
        let now: String = db
            .query_row("SELECT datetime('2026-01-06 23:59','utc')", [], |r| {
                r.get(0)
            })
            .unwrap();
        let today = statistics(&mut db, "today", None, &now).unwrap();
        assert_eq!(
            (
                today.totals.posts,
                today.totals.browse_videos,
                today.totals.warmup_seconds,
                today.totals.follows
            ),
            (0, 3, 4, 1)
        );
        let week = statistics(&mut db, "7d", Some("threads"), &now).unwrap();
        assert_eq!(
            (week.totals.posts, week.totals.follows, week.daily.len()),
            (1, 0, 2)
        );
        assert_eq!(week.daily[0].date, "2026-01-05");
        db.execute("DELETE FROM warmup_tasks", []).unwrap();
        let stats = statistics(&mut db, "all", None, &now).unwrap();
        assert_eq!((stats.totals.posts, stats.totals.browse_videos), (0, 3));
        db.execute("DELETE FROM activity_log", []).unwrap();
        assert!(statistics(&mut db, "all", None, &now)
            .unwrap()
            .daily
            .is_empty());
    }
}
