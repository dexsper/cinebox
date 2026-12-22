//! Files that cannot be read or written at the wrong moment.

use std::fs;

use super::*;

const SLOW_HEAD: &str = "await new Promise((done) => setTimeout(done, 500));";

impl Setup {
    fn records_file(&self) -> PathBuf {
        self.folder.path().join(RECORDS_FILE)
    }

    /// A folder in the place of the file makes every write fail.
    fn block_records(&self) {
        fs::remove_file(self.records_file()).unwrap();
        fs::create_dir(self.records_file()).unwrap();
    }

    fn unblock_records(&self) {
        fs::remove_dir(self.records_file()).unwrap();
    }

    fn written_record(&self) -> Value {
        let mut written: Value = serde_json::from_slice(&fs::read(self.records_file()).unwrap()).unwrap();

        written["plugins"][plugin().as_str()].take()
    }

    fn code_file(&self) -> PathBuf {
        let hash = String::from(self.registry.inner.record(&plugin()).unwrap().current.hash.clone());

        self.folder.path().join(CODE_FOLDER).join(plugin().as_str()).join(hash).join("bundle.json")
    }
}

/// With a plugin that has started, though the records could not be written at the end of the start.
async fn setup_with_a_stale_mark(test: &str) -> Setup {
    let setup = Setup::new(test).await;
    setup.install_file(Script { head: SLOW_HEAD, ..Script::default() }).await;

    let block = async {
        setup.wait_for_a_mark().await;
        setup.block_records();
    };

    let (answer, ()) = futures_util::join!(setup.run("return 1"), block);
    setup.unblock_records();

    assert_eq!(answer, Ok(json!(1)));
    assert!(!setup.is_marked());

    setup
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mark_that_could_not_be_removed_goes_with_the_next_change() {
    let setup = setup_with_a_stale_mark("mark-change").await;

    setup.registry.set_setting(&plugin(), "token", "hunter2".into()).await.unwrap();

    assert_eq!(setup.written_record()["starting"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mark_that_could_not_be_removed_goes_when_the_plugin_ends() {
    let setup = setup_with_a_stale_mark("mark-end").await;

    setup.registry.inner.living.close(&plugin()).await;

    assert_eq!(setup.written_record()["starting"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_is_understood_even_when_nothing_can_be_written() {
    let setup = Setup::with_plugin("crash-unwritten").await;
    setup.publish(Script { version: "1.1.0", ..Script::default() }).await;
    setup.check().await.unwrap();
    setup.registry.apply_update(&plugin()).await.unwrap();
    let (records_file, updated_code) = (setup.records_file(), setup.code_file());
    let Setup { registry, folder, .. } = setup;
    drop(registry);

    let mut records: Value = serde_json::from_slice(&fs::read(&records_file).unwrap()).unwrap();
    let record = &mut records["plugins"][plugin().as_str()];
    record["starting"] = json!([record["current"]["hash"]]);
    fs::write(&records_file, records.to_string()).unwrap();

    // In the place of the draft, so the records can still be read.
    fs::create_dir(records_file.with_extension("json.tmp")).unwrap();

    let reopened = open(folder.path(), Limits::default()).await.unwrap();
    let installed = reopened.plugin(&plugin()).unwrap();

    assert_eq!((installed.is_on(), installed.stop_reason()), (false, Some(&StopReason::AppCrashed)));
    assert_eq!(installed.manifest().version.to_string(), "1.0.0");
    assert!(updated_code.exists(), "the records on disk still mention it");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_could_only_not_be_read_is_not_refused() {
    let setup = Setup::with_plugin("unreadable-update").await;
    setup.publish(Script { version: "1.1.0", ..Script::default() }).await;
    setup.check().await.unwrap();
    setup.registry.apply_update(&plugin()).await.unwrap();
    fs::remove_file(setup.code_file()).unwrap();

    let answer = setup.run("return 1").await;

    assert_eq!((answer, setup.version().as_str()), (Ok(json!(1)), "1.0.0"));
    assert_eq!(setup.shown().refused_update(), None);
    assert_eq!(setup.check().await.unwrap(), UpdateCheck::Ready);

    setup.registry.apply_update(&plugin()).await.unwrap();

    assert_eq!((setup.run("return 1").await, setup.version().as_str()), (Ok(json!(1)), "1.1.0"));
}
