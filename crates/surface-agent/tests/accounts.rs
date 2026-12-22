//! A phone that is reserved for one account.
mod common;
#[path = "common/http.rs"]
mod http;

use common::{plan, temp_store, Folder, Phones, Scripted};
use http::Server;
use serde_json::{json, Value};
use std::sync::Arc;
use surface_agent::{
    command,
    store::{check_account, Ask, Customer, Refused, Store, Task, Work},
};

fn check(goal: &str, reference: Option<&str>) -> Work {
    Work {
        goal: goal.into(),
        reference: reference.map(str::to_owned),
        max_steps: 200,
        max_ms: 3_600_000,
    }
}

struct Setup {
    store: Arc<Store>,
    folder: Folder,
    ana: Customer,
    ben: Customer,
}

fn setup() -> Setup {
    let (store, folder) = temp_store();
    let ana = store.add_customer("ana", None).expect("a customer");
    let ben = store.add_customer("ben", None).expect("a customer");
    for (customer, serial) in [(&ana, "P1"), (&ana, "P2"), (&ben, "P3")] {
        store.give_phone(customer, serial).expect("a phone");
    }
    Setup {
        store,
        folder,
        ana,
        ben,
    }
}

impl Setup {
    fn submit(
        &self,
        reference: Option<&str>,
        phone: Option<&str>,
        account: Option<&str>,
    ) -> Result<Task, Refused> {
        let work = check("check the local test screen", reference);
        self.store.add_task(self.ana.id, &work, phone, account)
    }

    fn start(&self, task: &Task, serial: &str) -> bool {
        self.store.start(&task.id, serial).expect("an answer")
    }
}

fn status(out: Result<Task, Refused>) -> Option<u16> {
    out.expect_err("it is refused").status
}

#[test]
fn only_local_alias_identifiers_are_accepted() {
    let model = Arc::new(Scripted::new([plan("wait", json!({}))]));
    let server = Server::new(Phones::new(&["P1"]), model, None, |options| options);
    let ana = server.join("ana", &["P1"]);
    let submit = |account: &Value| {
        let body = json!({"goal": "check", "account": account});
        ana.tasks.post("/v1/tasks", body)
    };
    for account in [
        Value::Null,
        json!(123),
        json!({}),
        json!("a@b"),
        json!(" bad"),
        json!(""),
        json!("x".repeat(65)),
    ] {
        assert_eq!(submit(&account).0, 400, "{account}");
    }
    assert_eq!(check_account("qa_1"), Ok(()));
    let bound = server.store.bind_account(&ana.customer, "qa_1", "P1");
    bound.expect("bound");
    assert_eq!(submit(&json!("qa_1")).1["account"], "qa_1");
}

#[test]
fn bindings_are_bijective_per_customer_and_cannot_cross_ownership() {
    let set = setup();
    let (store, ana, ben) = (&set.store, &set.ana, &set.ben);
    store.bind_account(ana, "qa", "P1").expect("bound");
    assert!(store.bind_account(ana, "qa", "P2").is_err());
    assert!(store.bind_account(ana, "second", "P1").is_err());
    assert!(store.bind_account(ben, "qa", "P1").is_err());
    store.bind_account(ben, "qa", "P3").expect("bound");
    let bens = store.add_task(ben.id, &check("check", None), None, Some("qa"));
    assert_eq!(bens.expect("a task").phone.as_deref(), Some("P3"));
    assert_eq!(status(set.submit(None, None, Some("other"))), Some(404));
    assert_eq!(status(set.submit(None, Some("P3"), Some("qa"))), Some(404));
    assert_eq!(status(set.submit(None, Some("P2"), Some("qa"))), Some(409));
    assert_eq!(status(set.submit(None, Some("P1"), None)), Some(409));
    assert!(store.take_phone("P1").is_err());
}

#[test]
fn an_alias_pins_the_task_through_retries_pauses_and_recovery() {
    let set = setup();
    let (store, ana) = (&set.store, &set.ana);
    store.bind_account(ana, "qa", "P1").expect("bound");
    let submit = || set.submit(Some("check-1"), None, Some("qa"));
    let task = submit().expect("a task");
    assert_eq!(task.phone.as_deref(), Some("P1"));
    assert_eq!(submit().expect("the same task").id, task.id);
    assert_eq!(status(set.submit(Some("check-1"), None, None)), Some(409));
    assert!(!set.start(&task, "P2"));
    assert!(!set.start(&task, "P3"));
    assert!(set.start(&task, "P1"));
    store.recover().expect("recovered");
    assert!(!set.start(&task, "P2"));
    store.ask(ana.id, &task.id, Ask::Pause).expect("paused");
    assert!(store.unbind_account(ana, "qa").is_err());
    store.ask(ana.id, &task.id, Ask::Cancel).expect("cancelled");
    store.unbind_account(ana, "qa").expect("unbound");
    store.take_phone("P1").expect("taken");
}

#[test]
fn a_new_binding_excludes_previously_queued_general_tasks_at_claim_time() {
    let set = setup();
    let (store, ana) = (&set.store, &set.ana);
    let general = set.submit(None, None, None).expect("a task");
    store.bind_account(ana, "qa", "P1").expect("bound");
    assert!(!set.start(&general, "P1"));
    assert_eq!(store.get(&general.id).expect("the task").serial, None);
    assert!(set.start(&general, "P2"));
    assert!(store.bind_account(ana, "other", "P2").is_err());
}

#[test]
fn operator_cli_persists_the_binding_across_store_opens() {
    let set = setup();
    // No other test of this file reads it.
    std::env::set_var("PHONE_AGENT_DIR", &set.folder.0);
    let cli = |words: &[&str]| {
        let mut all = vec!["account".to_owned()];
        all.extend(words.iter().map(|word| word.to_string()));
        command::run(&all, &set.folder.0).expect("the command works")
    };
    cli(&["bind", "ana", "qa", "P1"]);
    let anas = cli(&["list", "ana"]);
    let found = anas.lines().any(|line| {
        let after = line.find("qa").map(|at| &line[at..]);
        after.is_some_and(|after| after.contains("P1"))
    });
    assert!(found, "{anas}");
    let bens = cli(&["list", "ben"]);
    assert!(!bens.contains("qa"), "{bens}");
    cli(&["unbind", "ana", "qa"]);
    let task = set.submit(None, Some("P1"), None).expect("a task");
    assert_eq!(task.phone.as_deref(), Some("P1"));
}

#[test]
fn a_pre_binding_store_upgrades_without_losing_existing_queued_jobs() {
    let set = setup();
    let task = set.submit(None, Some("P1"), None).expect("a task");
    let old = rusqlite::Connection::open(set.folder.0.join("tasks.db")).expect("the database");
    old.execute_batch(
        "DROP INDEX phones_by_account;
         ALTER TABLE phones DROP COLUMN account;
         ALTER TABLE tasks DROP COLUMN account;",
    )
    .expect("made old");
    drop(old);
    let upgraded = Store::open(&set.folder.0).expect("an upgraded store");
    assert_eq!(upgraded.get(&task.id).expect("the task").account, None);
    assert!(upgraded.start(&task.id, "P1").expect("an answer"));
}
