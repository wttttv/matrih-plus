use super::*;

const IG: &str = "https://www.instagram.com/p/ABC123/";
const TH: &str = "https://www.threads.com/t/ABC123";
const CHOICES: &str = " A###B\r\n\n Second \n Third ";

#[test]
fn post_action_external_target_and_duration_contract() {
    let config = json!({
        "target_post_urls":[null," ",IG,"https://instagram.com/reel/ABC123?igsh=ref"],
        "target_post_url":"https://foreign.test/p/no-match",
        "view_durations":[5,2],"view_duration":40
    });
    let (action, posts, settings) = external_input("view", Platform::Instagram, &config).unwrap();
    assert_eq!(action, Action::View);
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].code, "ABC123");
    assert_eq!(settings.view_durations, [2, 2]);

    for (config, expected) in [
        (json!({"view_durations":[-4,0]}), [1, 1]),
        (json!({"view_durations":[null,null]}), [5, 30]),
        (json!({"view_durations":[5],"view_duration":"12"}), [12, 12]),
        (
            json!({"view_durations":[5,30,50],"view_duration":0}),
            [1, 1],
        ),
        (json!({"view_durations":[], "view_duration":null}), [10, 10]),
    ] {
        assert_eq!(
            Settings::read(&config, &[Action::View])
                .unwrap()
                .view_durations,
            expected
        );
    }

    let alias = "https://www.threads.net/@someone/post/ABC123?x=1";
    let (_, posts, _) = external_input(
        "repost",
        Platform::Threads,
        &json!({"target_post_urls":[null," "],"target_post_url":format!("{alias},\n{TH}")}),
    )
    .unwrap();
    assert_eq!(posts.len(), 1);
    assert!(schema("repost", Platform::Instagram).is_err());
    for url in [
        "https://threads.com.evil.test/t/ABC123",
        "https://threads.com/t/ABC123/comment/DEF123",
        "https://threads.com/t/ABC123?%63omment_id=DEF123",
        "https://name@threads.com/t/ABC123",
        "https://threads.com:443/t/ABC123",
        "https://threads.com/t/OLD123/../ABC123",
    ] {
        assert!(post_url(url, Platform::Threads).is_err(), "{url}");
    }
    assert!(external_input(
        "view",
        Platform::Threads,
        &json!({"target_post_urls":[format!("{TH},{TH}")],"target_post_url":TH})
    )
    .is_err());
    assert!(external_input(
        "comment",
        Platform::Threads,
        &json!({"target_post_url":TH,"comment_content":"  "})
    )
    .is_err());
}

fn fixture(platform: Platform, actions: Vec<Action>) -> (Connection, Plan) {
    let mut db = Connection::open_in_memory().unwrap();
    crate::accounts::migrate(&mut db).unwrap();
    warmup::queue::initialize(&db).unwrap();
    let mut targets = Vec::new();
    for (id, name, serial, user) in [(7, "owner", "REAL", 10), (8, "writer", "SIDE", 12)] {
        db.execute("INSERT INTO account(id,email,pwd,username,device,packagename,platform) VALUES(?,'','',?,?,?,?)",
            params![id,name,serial,"com.fixture.posts",platform.name()]).unwrap();
        targets.push(serde_json::from_value(json!({
            "account_id":id,"username":name,"serial":serial,"package":"com.fixture.posts","android_user":user
        })).unwrap());
    }
    let options =
        serde_json::from_value(json!({"platform":platform,"min_interval":2,"max_interval":2}))
            .unwrap();
    let template = if platform == Platform::Instagram {
        IG
    } else {
        TH
    };
    let links = ["ABC123", "DEF123", "GHI123"]
        .iter()
        .map(|code| post_url(&template.replace("ABC123", code), platform).unwrap())
        .collect();
    let settings = Settings::read(
        &json!({"view_duration":2,"comment_content":CHOICES,"comment_order":"sequential"}),
        &actions,
    )
    .unwrap();
    (
        db,
        Plan {
            options,
            targets,
            links,
            actions,
            settings,
        },
    )
}

fn enqueue(db: &mut Connection, plan: &Plan, source: &str) -> Vec<i64> {
    plan.enqueue(db, &HashMap::new(), &SqlValue::Integer(100), source, None)
        .unwrap()
}

fn load(db: &Connection, id: i64) -> Job {
    let raw = db
        .query_row(
            "SELECT json_extract(config,'$.post_action') FROM warmup_tasks WHERE id=?",
            [id],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn post_action_plan_keeps_frozen_payload_and_checks_all_bindings_before_insert() {
    for platform in [Platform::Instagram, Platform::Threads] {
        let (mut db, plan) = fixture(platform, vec![Action::View, Action::Comment]);
        db.execute(
            "INSERT INTO account_match_binding VALUES(8,'SIDE','com.fixture.posts',14)",
            [],
        )
        .unwrap();
        assert!(plan
            .enqueue(
                &mut db,
                &HashMap::new(),
                &SqlValue::Integer(100),
                "mcp",
                None
            )
            .is_err());
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute(
            "UPDATE account_match_binding SET android_user=12 WHERE account=8",
            [],
        )
        .unwrap();
        db.execute_batch("CREATE TRIGGER stop_second BEFORE INSERT ON api_task_params WHEN
            json_extract(NEW.script_config,'$.post_action.post.code')='DEF123' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        assert!(plan
            .enqueue(
                &mut db,
                &HashMap::new(),
                &SqlValue::Integer(100),
                "api",
                None
            )
            .is_err());
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute_batch("DROP TRIGGER stop_second").unwrap();
        let ids = enqueue(&mut db, &plan, "mcp");
        assert_eq!(ids.len(), 12);
        assert_eq!(load(&db, ids[0]).view_seconds, 2);
        assert_eq!(load(&db, ids[1]).comment.as_deref(), Some("Second"));
        assert_eq!(load(&db, ids[3]).comment.as_deref(), Some("A###B"));
        assert_eq!(load(&db, ids[6]).target.android_user, 12);
        let due: i64 = db
            .query_row(
                "SELECT due FROM warmup_tasks WHERE id=?",
                [ids[11]],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(due, 100 + 11 * 120);
        let mut comments = plan.clone();
        comments.actions = vec![Action::Comment];
        for (source, first) in [("api", "Second"), ("mcp", "A###B")] {
            let ids = enqueue(&mut db, &comments, source);
            assert_eq!(ids.len(), 6);
            assert_eq!(load(&db, ids[0]).comment.as_deref(), Some(first));
            assert_eq!(load(&db, ids[3]).comment.as_deref(), Some(first));
        }
    }
}

fn event(
    db: &mut Connection,
    id: i64,
    job: &Job,
    session: &str,
    verify: bool,
    name: &str,
    fields: Value,
) -> Result<String, String> {
    let mut data = json!({"event":format!("post_action_{name}"),"owner":job.target.username,"post":job.post.code,"operation":job.action});
    data.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    journal::Journal {
        id,
        session,
        job,
        verify,
    }
    .event(db, &HashMap::new(), &data)
}

fn start(db: &Connection, id: i64, session: &str) {
    db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [id])
        .unwrap();
    db.execute(
        "UPDATE activity_session SET token=? WHERE task=?",
        params![session, id],
    )
    .unwrap();
}

#[test]
fn post_action_comment_hold_recovery_and_receipt_are_atomic() {
    for platform in [Platform::Instagram, Platform::Threads] {
        let (mut db, mut plan) = fixture(platform, vec![Action::Comment]);
        plan.targets.truncate(1);
        plan.links.truncate(1);
        let first = enqueue(&mut db, &plan, "ui")[0];
        let second = enqueue(&mut db, &plan, "mcp")[0];
        let job = load(&db, first);
        let duplicate = load(&db, second);
        start(&db, first, "old");
        start(&db, second, "duplicate");
        let fields = |text: String| json!({"text":text,"baseline":{"ids":["prior"],"count":1}});
        let incomplete = json!({"text":job.comment,"baseline":{"ids":["prior"],"count":null}});
        assert!(event(&mut db, first, &job, "old", false, "permit", incomplete).is_err());
        assert!(journal::held(&db, first).unwrap().is_none());
        let permit = event(
            &mut db,
            first,
            &job,
            "old",
            false,
            "permit",
            fields(job.comment.clone().unwrap()),
        )
        .unwrap();
        assert!(event(
            &mut db,
            second,
            &duplicate,
            "duplicate",
            false,
            "permit",
            fields(duplicate.comment.clone().unwrap())
        )
        .is_err());
        assert!(db
            .execute("DELETE FROM warmup_tasks WHERE id=?", [first])
            .is_err());
        recover(&mut db, &[]).unwrap();
        assert_eq!(settle(&db, first, "failed", "").unwrap().0, "uncertain");
        assert_eq!(
            crate::tasks::retry_task_row(&db, first, "FOREIGN").unwrap(),
            1
        );
        start(&db, first, "fresh");
        let receipt = |id| json!({"outcome":"confirmed","comment_id":id,"count":2,"permit":permit,"text":job.comment});
        assert!(event(&mut db, first, &job, "old", false, "result", receipt("new")).is_err());
        assert!(event(
            &mut db,
            first,
            &job,
            "fresh",
            true,
            "permit",
            fields(job.comment.clone().unwrap())
        )
        .is_err());
        assert!(event(
            &mut db,
            first,
            &job,
            "fresh",
            true,
            "readback",
            receipt("prior")
        )
        .is_err());
        db.execute_batch("CREATE TRIGGER stop_log BEFORE INSERT ON activity_log BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        assert!(event(
            &mut db,
            first,
            &job,
            "fresh",
            true,
            "readback",
            receipt("new")
        )
        .is_err());
        assert!(journal::held(&db, first).unwrap().is_some());
        db.execute_batch("DROP TRIGGER stop_log").unwrap();
        assert_eq!(
            event(
                &mut db,
                first,
                &job,
                "fresh",
                true,
                "readback",
                receipt("new")
            )
            .unwrap(),
            "ok"
        );
        assert!(event(
            &mut db,
            first,
            &job,
            "fresh",
            true,
            "readback",
            receipt("new")
        )
        .is_err());
        recover(&mut db, &[]).unwrap();
        assert_eq!(settle(&db, first, "failed", "").unwrap().0, "completed");
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM activity_log WHERE task_id=?",
                [first],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn post_action_view_only_completes_at_exact_proven_interval() {
    let (mut db, mut plan) = fixture(Platform::Threads, vec![Action::View]);
    plan.targets.truncate(1);
    plan.links.truncate(1);
    let id = enqueue(&mut db, &plan, "ui")[0];
    let job = load(&db, id);
    start(&db, id, "watch");
    assert_eq!(
        event(
            &mut db,
            id,
            &job,
            "watch",
            false,
            "view",
            json!({"viewed_ms":1100})
        )
        .unwrap(),
        "ok"
    );
    assert!(event(
        &mut db,
        id,
        &job,
        "watch",
        false,
        "view",
        json!({"viewed_ms":1099})
    )
    .is_err());
    let (state, message) = settle(&db, id, "cancelled", "Stop").unwrap();
    assert_eq!(state, "cancelled");
    assert!(message.contains("1100 ms"));
    assert!(event(
        &mut db,
        id,
        &job,
        "watch",
        false,
        "view",
        json!({"viewed_ms":2001})
    )
    .is_err());
    assert_eq!(
        event(
            &mut db,
            id,
            &job,
            "watch",
            false,
            "view",
            json!({"viewed_ms":2000})
        )
        .unwrap(),
        "ok"
    );
    assert_eq!(
        settle(&db, id, "failed", "Lost response").unwrap().0,
        "completed"
    );
    assert!(event(
        &mut db,
        id,
        &job,
        "watch",
        false,
        "view",
        json!({"viewed_ms":2000})
    )
    .is_err());
}
