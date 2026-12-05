use super::*;

#[test]
fn profile_action_external_targets_use_array_before_scalar_and_deduplicate() {
    for config in [
        json!({"target_users":[null," @Alice ","ALICE","","Bob"],"target_user":"other"}),
        json!({"target_users":[null,"  "],"target_user":"  @Alice,\r\nALICE\nbob"}),
        json!({"target_users":null,"target_user":"Alice,bob"}),
    ] {
        let (method, list)=external_input(&config).unwrap();
        assert_eq!(method,Access::Direct);
        assert_eq!(list.names,["alice","bob"]);
    }
    assert_eq!(external_input(&json!({"target_user":"Alice","access_method":"search"})).unwrap().0,Access::Search);
    for config in [json!({"target_users":["A,B"],"target_user":"fallback"}),
        json!({"target_user":"Alice","access_method":""}),json!({"target_user":"Alice","access_method":"SEARCH"}),
        json!({"target_users":[null,"  "]}),json!({"target_user":"Alice","force":true})] {
        assert!(external_input(&config).is_err());
    }
}

fn fixture(platform: Platform, operation: Operation) -> (Connection, Plan) {
    let mut db=Connection::open_in_memory().unwrap();
    crate::accounts::migrate(&mut db).unwrap();
    warmup::queue::initialize(&db).unwrap();
    for (id, name, serial) in [(7,"owner","REAL"),(8,"other","SIDE")] {
        db.execute("INSERT INTO account(id,email,pwd,username,device,packagename,platform) VALUES(?,'','',?,?,?,?)",
            params![id,name,serial,"com.fixture.app",platform.name()]).unwrap();
    }
    let options=serde_json::from_value(json!({"platform":platform})).unwrap();
    let targets=[(7,"owner","REAL",10),(8,"other","SIDE",12)].into_iter().map(|(id,name,serial,user)| {
        serde_json::from_value(json!({"account_id":id,"username":name,"serial":serial,"package":"com.fixture.app","android_user":user})).unwrap()
    }).collect();
    (db, Plan { action:operation, method:Access::Search, options, targets, recipients:vec!["alice".into(),"bob".into(),"cy".into()] })
}

#[test]
fn profile_action_duplicate_rejects_drift_until_explicit_reassignment() {
    let (_,plan)=fixture(Platform::Instagram,Operation::Follow);
    let previous=plan.targets[0].clone();
    assert!(check_copied_target(std::slice::from_ref(&previous),Some(&previous)).is_ok());
    let mut changed=previous.clone();
    changed.android_user=14;
    assert!(check_copied_target(std::slice::from_ref(&changed),Some(&previous)).is_err());
    assert!(check_copied_target(std::slice::from_ref(&changed),None).is_ok());
}

#[test]
fn profile_action_plan_fanout_and_changed_binding_are_atomic() {
    for platform in [Platform::Instagram,Platform::Threads] {
        let (mut db,plan)=fixture(platform,Operation::Unfollow);
        let aliases=HashMap::new();
        db.execute("INSERT INTO account_match_binding VALUES(8,'SIDE','com.fixture.app',9)",[]).unwrap();
        assert!(plan.enqueue(&mut db,&aliases,&SqlValue::Integer(1),"mcp",None).unwrap_err().contains("Update the preview"));
        assert_eq!(db.query_row("SELECT count(*) FROM warmup_tasks",[],|row|row.get::<_,i64>(0)).unwrap(),0);
        db.execute("UPDATE account_match_binding SET android_user=12 WHERE account=8",[]).unwrap();
        db.execute_batch("CREATE TRIGGER reject_other BEFORE INSERT ON api_task_params WHEN json_extract(NEW.script_config,'$.username')='owner'
            BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        assert!(plan.enqueue(&mut db,&aliases,&SqlValue::Integer(1),"mcp",None).is_err());
        assert_eq!(db.query_row("SELECT count(*) FROM warmup_tasks",[],|row|row.get::<_,i64>(0)).unwrap(),0);
        db.execute_batch("DROP TRIGGER reject_other").unwrap();
        let ids=plan.enqueue(&mut db,&aliases,&SqlValue::Integer(1),"mcp",None).unwrap();
        assert_eq!(ids.len(),6);
        assert_eq!(plan.details()[3]["android_user"],12);
        let read=ids.into_iter().map(|id|db.query_row("SELECT json_extract(config,'$.username'),json_extract(config,'$.profile_action.recipient') FROM warmup_tasks WHERE id=?",[id],
            |row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap()).collect::<Vec<_>>();
        assert_eq!(read.iter().map(|(who,peer)|(who.as_str(),peer.as_str())).collect::<Vec<_>>(),
            [("owner","alice"),("owner","bob"),("owner","cy"),("other","alice"),("other","bob"),("other","cy")]);
    }
}

fn event(db: &mut Connection, id:i64, job:&Job, session:&str, verify:bool, step:&str, permit:&str, outcome:&str) -> Result<String,String> {
    journal::Journal { id, session, job, verify }.event(db,&HashMap::new(),&json!({
        "event":format!("profile_action_{step}"),"owner":job.target.username,"recipient":job.recipient,
        "operation":job.action,"permit":permit,"outcome":outcome
    }))
}

fn load(db:&Connection,id:i64) -> Job {
    let raw=db.query_row("SELECT json_extract(config,'$.profile_action') FROM warmup_tasks WHERE id=?",[id],|row|row.get::<_,String>(0)).unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn profile_action_hold_rejects_stale_and_duplicate_permissions_and_receipts() {
    for (platform,action) in [(Platform::Instagram,Operation::Unfollow),(Platform::Threads,Operation::Follow)] {
        let (mut db,mut plan)=fixture(platform,action);
        plan.targets.truncate(1);
        plan.recipients.truncate(1);
        let ids=(0..2).map(|_|plan.enqueue(&mut db,&HashMap::new(),&SqlValue::Integer(0),"ui",None).unwrap()[0]).collect::<Vec<_>>();
        let (first,second)=(ids[0],ids[1]);
        db.execute_batch("UPDATE warmup_tasks SET state='running'; UPDATE activity_session SET token='old-'||task;").unwrap();
        let job=load(&db,first);
        let old=format!("old-{first}");
        let permit=event(&mut db,first,&job,&old,false,"permit","","").unwrap();
        assert!(event(&mut db,first,&job,&old,false,"permit","","").is_err());
        assert!(event(&mut db,second,&job,&format!("old-{second}"),false,"permit","","").is_err());
        assert!(db.execute("DELETE FROM warmup_tasks WHERE id=?",[first]).is_err());
        if action==Operation::Unfollow {
            assert_eq!(event(&mut db,first,&job,&old,false,"confirm",&permit,"").unwrap(),"ok");
            assert!(event(&mut db,first,&job,&old,false,"confirm",&permit,"").is_err());
            assert!(event(&mut db,first,&job,&old,false,"result",&permit,"not_tapped").is_err());
        }
        journal::recover(&mut db,&[]).unwrap();
        assert_eq!(journal::settle(&db,first,"failed","").unwrap().0,"uncertain");
        assert_eq!(crate::tasks::retry_all_rows(&db).unwrap(),1); // Only the unrelated failed row.
        assert_eq!(crate::tasks::retry_task_row(&db,first,"FOREIGN").unwrap(),1);
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?",[first]).unwrap();
        db.execute("UPDATE activity_session SET token='fresh' WHERE task=?",[first]).unwrap();
        assert!(event(&mut db,first,&job,&old,false,"result",&permit,"confirmed").is_err());
        assert!(event(&mut db,first,&job,"fresh",true,"permit","","").is_err());
        db.execute_batch("CREATE TRIGGER reject_log BEFORE INSERT ON activity_log BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        let outcome=if action==Operation::Follow {"requested"} else {"confirmed"};
        assert!(event(&mut db,first,&job,"fresh",true,"readback","",outcome).is_err());
        assert!(journal::armed(&db,first).unwrap());
        db.execute_batch("DROP TRIGGER reject_log").unwrap();
        assert_eq!(event(&mut db,first,&job,"fresh",true,"readback","",outcome).unwrap(),"ok");
        assert!(event(&mut db,first,&job,"fresh",true,"readback","",outcome).is_err());
        journal::recover(&mut db,&[]).unwrap();
        assert_eq!(journal::settle(&db,first,"failed","").unwrap().0,"completed");
        let rows=db.query_row("SELECT count(*),min(status) FROM activity_log WHERE task_id=?",[first],
            |row|Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?))).unwrap();
        assert_eq!(rows,(1,if outcome=="requested" {"pending"} else {"success"}.to_owned()));
    }
}

#[test]
fn profile_action_hold_survives_a_second_saved_record_for_the_same_profile() {
    let (mut db,mut plan)=fixture(Platform::Instagram,Operation::Follow);
    db.execute("UPDATE account SET username='owner' WHERE id=8",[]).unwrap();
    plan.targets[1].username="owner".into();
    plan.recipients.truncate(1);
    let ids=plan.enqueue(&mut db,&HashMap::new(),&SqlValue::Integer(0),"mcp",None).unwrap();
    db.execute_batch("UPDATE warmup_tasks SET state='running'; UPDATE activity_session SET token='session-'||task;").unwrap();
    let first=load(&db,ids[0]);
    let second=load(&db,ids[1]);
    assert_ne!(first.target.account_id,second.target.account_id);
    assert_ne!(first.target.serial,second.target.serial);
    let session=format!("session-{}",ids[0]);
    let permit=event(&mut db,ids[0],&first,&session,false,"permit","","").unwrap();
    let second_session=format!("session-{}",ids[1]);
    assert!(event(&mut db,ids[1],&second,&second_session,false,"permit","","").is_err());
    assert!(event(&mut db,ids[1],&second,&second_session,false,"observe","","already").is_err());
    assert_eq!(event(&mut db,ids[0],&first,&session,false,"result",&permit,"not_tapped").unwrap(),"ok");
    assert!(event(&mut db,ids[1],&second,&second_session,false,"permit","","").is_ok());
}
