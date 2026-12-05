use super::*;

struct Fixture {
    db: Connection,
    target: Destination,
    settings: Settings,
}

impl Fixture {
    fn new() -> Self {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch("INSERT INTO account(id,email,pwd,username,device,packagename,platform)
            VALUES(7,'','','owner','REAL','com.fixture.th','threads');
            INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(3,'REAL','{\"script\":\"follow_back\"}',1,'running');
            UPDATE activity_session SET token='initial' WHERE task=3;").unwrap();
        let target=serde_json::from_value(json!({"account_id":7,"username":"owner","serial":"REAL",
            "package":"com.fixture.th","android_user":10,"configured_user":"10"})).unwrap();
        let settings=Settings::read(&json!({"enable_send_message":true,"message_content":"before\n###\nafter","max_follow_count":2})).unwrap();
        Self { db,target,settings }
    }

    fn event(&mut self, session: &str, verify: bool, data: Value) -> Result<Value,String> {
        ledger::Journal { id:3, session, platform:Platform::Threads, target:&self.target, settings:&self.settings, verify }
            .event(&mut self.db,&HashMap::new(),&data)
    }

    fn permit(&mut self, who: &str, operation: &str, session: &str) -> Result<Value,String> {
        self.event(session,false,json!({"event":"follow_back_permit","owner":"owner","recipient":who,
            "operation":operation,"payload":"before\n###\nafter","proof":{"dialog":"dialog_1","ids":["old"]}}))
    }

    fn receipt(&mut self, who: &str, operation: &str, token: &Value, outcome: &str) -> Result<Value,String> {
        self.event("initial",false,json!({"event":"follow_back_result","recipient":who,
            "operation":operation,"permit":token,"outcome":outcome}))
    }
}

#[test]
fn follow_back_settings_have_bounded_typed_limits_and_whole_message() {
    for (raw, expected) in [(json!({}),20),(json!({"max_follow_count":0}),1),
        (json!({"max_follow_count":1}),1),(json!({"max_follow_count":10001}),10000)] {
        assert_eq!(Settings::read(&raw).unwrap().max_follow_count,expected);
    }
    for rejected in [json!({"max_follow_count":-1}),json!({"max_follow_count":"-1"}),json!({"max_follow_count":1.0}),
        json!({"enable_send_message":1}),json!({"insert_emoji":null}),json!({"sender":"foreign"}),
        json!({"enable_send_message":true,"message_content":" \n\u{2003}"})] {
        assert!(Settings::read(&rejected).is_err());
    }
    let text=Settings::read(&json!({"enable_send_message":true,"message_content":"  first\n###\nsecond\t"})).unwrap();
    assert_eq!(text.message_content,"first\n###\nsecond");
}

#[test]
fn follow_back_protocol_separates_operations_and_counts_grants() {
    let mut f=Fixture::new();
    assert!(f.permit("alice","message","initial").is_err());
    let follow=f.permit("alice","follow","initial").unwrap();
    assert_eq!(f.permit("alice","message","initial").unwrap(),"held");
    assert!(f.receipt("mallory","follow",&follow,"confirmed").is_err());
    assert!(f.receipt("alice","message",&follow,"confirmed").is_err());
    assert_eq!(f.receipt("alice","follow",&follow,"confirmed").unwrap(),"ok");
    assert!(f.receipt("alice","follow",&follow,"confirmed").is_err());
    let dm=f.permit("alice","message","initial").unwrap();
    assert_ne!(follow,dm);
    f.receipt("alice","message",&dm,"confirmed").unwrap();
    let request=f.permit("bob","follow","initial").unwrap();
    f.receipt("bob","follow",&request,"requested").unwrap();
    assert!(f.permit("bob","message","initial").is_err());
    assert_eq!(f.permit("carol","follow","initial").unwrap(),"limit");
    assert_eq!(f.permit("alice","follow","initial").unwrap(),"duplicate");
    assert_eq!(ledger::snapshot(&f.db,3).unwrap()["used"],2);
    let events:i64=f.db.query_row("SELECT count(*) FROM activity_log WHERE task_id=3",[],|r|r.get(0)).unwrap();
    assert_eq!(events,3);
}

#[test]
fn follow_back_lost_reply_is_held_and_retry_only_reads() {
    let mut f=Fixture::new();
    let follow=f.permit("alice","follow","initial").unwrap();
    f.receipt("alice","follow",&follow,"confirmed").unwrap();
    let dm=f.permit("alice","message","initial").unwrap();
    recover(&mut f.db,&[]).unwrap();
    assert_eq!(settle(&f.db,3,"failed","end").unwrap().0,"uncertain");
    assert_eq!(ledger::snapshot(&f.db,3).unwrap()["held"]["proof"]["ids"][0],"old");
    assert!(f.receipt("alice","message",&dm,"confirmed").is_err());
    assert_eq!(crate::tasks::retry_all_rows(&f.db).unwrap(),0);
    assert_eq!(crate::tasks::retry_task_row(&f.db,3,"foreign").unwrap(),1);
    let serial:String=f.db.query_row("SELECT serial FROM warmup_tasks WHERE id=3",[],|r|r.get(0)).unwrap();
    assert_eq!(serial,"REAL");
    f.db.execute_batch("UPDATE warmup_tasks SET state='running' WHERE id=3; UPDATE activity_session SET token='manual' WHERE task=3;").unwrap();
    assert!(f.event("manual",true,json!({"event":"follow_back_permit","recipient":"alice","operation":"message"})).is_err());
    let observation=json!({"event":"follow_back_readback","recipient":"alice","operation":"message","outcome":"confirmed"});
    assert_eq!(f.event("manual",true,observation.clone()).unwrap(),"ok");
    assert!(f.event("manual",true,observation).is_err());
    recover(&mut f.db,&[]).unwrap();
    let state:String=f.db.query_row("SELECT state FROM warmup_tasks WHERE id=3",[],|r|r.get(0)).unwrap();
    assert_eq!(state,"completed");
}

#[test]
fn follow_back_known_follow_survives_observation_and_message_retry_boundaries() {
    let mut f=Fixture::new();
    let follow=f.permit("alice","follow","initial").unwrap();
    f.db.execute_batch("CREATE TRIGGER unavailable_activity BEFORE INSERT ON activity_log BEGIN SELECT RAISE(FAIL,'test'); END;").unwrap();
    assert!(f.receipt("alice","follow",&follow,"confirmed").is_err());
    assert_eq!(ledger::snapshot(&f.db,3).unwrap()["held"]["operation"],"follow");
    f.db.execute_batch("DROP TRIGGER unavailable_activity;").unwrap();
    f.receipt("alice","follow",&follow,"confirmed").unwrap();
    assert_eq!(ledger::snapshot(&f.db,3).unwrap()["pending_messages"],json!(["alice"]));
    f.db.execute("UPDATE activity_session SET token='fresh' WHERE task=3",[]).unwrap();
    assert!(f.permit("alice","message","initial").is_err());
    assert!(f.permit("alice","message","fresh").unwrap().as_str().unwrap().len()==36);
}

#[test]
fn follow_back_transaction_rejects_changed_binding_and_saves_only_task_snapshot() {
    let mut f=Fixture::new();
    let plan=FollowPlan { options:serde_json::from_value(json!({"platform":"threads"})).unwrap(),
        settings:f.settings.clone(), targets:vec![f.target.clone()] };
    f.db.execute("UPDATE account SET device='OTHER' WHERE id=7",[]).unwrap();
    assert!(plan.enqueue(&mut f.db,&HashMap::new(),&SqlValue::Integer(12),"mcp",None).is_err());
    assert!(f.permit("alice","follow","initial").is_err());
    f.db.execute("UPDATE account SET device='REAL' WHERE id=7",[]).unwrap();
    let ids=plan.enqueue(&mut f.db,&HashMap::new(),&SqlValue::Integer(12),"mcp",None).unwrap();
    let raw:String=f.db.query_row("SELECT script_config FROM api_task_params WHERE task_id=?",[ids[0]],|r|r.get(0)).unwrap();
    let saved:Value=serde_json::from_str(&raw).unwrap();
    assert_eq!(saved["follow_back_settings"]["message_content"],"before\n###\nafter");
    assert_eq!(saved["follow_back_target"]["android_user"],10);
}

#[tokio::test]
async fn follow_back_loopback_preserves_both_kinds_of_lost_grant() {
    for operation in ["follow","message"] {
        let mut f=Fixture::new();
        if operation=="message" {
            let follow=f.permit("alice","follow","initial").unwrap();
            f.receipt("alice","follow",&follow,"confirmed").unwrap();
        }
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr=listener.local_addr().unwrap();
        let request=json!({"event":"follow_back_permit","owner":"owner","recipient":"alice","operation":operation,
            "payload":"before\n###\nafter","proof":{"dialog":"dialog_1","ids":["old"]}});
        let server=async {
            let (socket,_)=listener.accept().await.unwrap();
            let (reader,mut writer)=socket.into_split();
            let mut reader=BufReader::new(reader);
            let bytes=diagnosis::read_frame(&mut reader).await.unwrap();
            let request=serde_json::from_slice(&bytes).unwrap();
            let answer=f.event("initial",false,request).unwrap();
            writer.write_all(format!("{}\n",answer.as_str().unwrap()).as_bytes()).await.unwrap();
            assert!(diagnosis::read_frame(&mut reader).await.is_err());
            recover(&mut f.db,&[]).unwrap();
            assert_eq!(ledger::snapshot(&f.db,3).unwrap()["held"]["operation"],operation);
            let held:String=f.db.query_row("SELECT state FROM warmup_tasks WHERE id=3",[],|r|r.get(0)).unwrap();
            assert_eq!(held,"uncertain");
            assert!(f.receipt("alice",operation,&answer,"confirmed").is_err());
        };
        let client=async {
            let stream=tokio::net::TcpStream::connect(addr).await.unwrap();
            let (reader,mut writer)=stream.into_split();
            writer.write_all(format!("{request}\n").as_bytes()).await.unwrap();
            let permit=diagnosis::read_frame(&mut BufReader::new(reader)).await.unwrap();
            assert_eq!(std::str::from_utf8(&permit).unwrap().trim().len(),36);
        };
        tokio::join!(server,client);
    }
}
