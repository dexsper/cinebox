//! Plugins that call a function of the engine which looks at no limit and takes ages.

use std::time::Instant;

use super::*;

/// Goes on for about 8 seconds, longer than anything here waits for the thread. It ends at all only to leave the
/// processor to the other tests.
const STUBBORN_LOOP: &str = "Array.prototype.reverse.call({ length: 2.5e8 });";

/// More than the two seconds a thread gets to stop, and less than [`STUBBORN_LOOP`] takes.
const MAX_STOP_TIME: Duration = Duration::from_secs(5);

impl Setup {
    /// With the default [`Script`], which counts as hung before [`STUBBORN_LOOP`] ends.
    async fn impatient(test: &str) -> Self {
        let setup = Self::with_limits(test, Limits { busy: Duration::from_secs(1), ..Limits::default() }).await;
        setup.install_from_link().await;

        setup
    }

    /// Leaves the plugin inside [`STUBBORN_LOOP`].
    async fn get_stuck(&self) {
        let call = script_call(STUBBORN_LOOP).timeout(Duration::from_millis(100));

        assert_eq!(self.registry.call(&plugin(), &call).await, Err(CallError::TimedOut));
    }
}

/// What `work` gives, if it does not wait for the thread of the plugin.
async fn soon<T>(work: impl Future<Output = T>) -> T {
    timeout(MAX_STOP_TIME, work).await.expect("the thread of the plugin holds everything up")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_is_stuck_counts_as_hung_though_nobody_calls_it() {
    let setup = Setup::impatient("stuck").await;

    setup.get_stuck().await;
    wait_until("nobody noticed", || setup.shown().stop_reason() == Some(&StopReason::Hung)).await;

    assert_eq!(setup.run("return 1").await, Err(CallError::Stopped(StopReason::Hung)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_is_stuck_can_be_turned_off_and_on() {
    let setup = Setup::impatient("stuck-off").await;
    setup.fill_in().await;
    setup.get_stuck().await;

    soon(setup.registry.turn_off(&plugin())).await.unwrap();
    setup.registry.turn_on(&plugin()).await.unwrap();

    assert_eq!(setup.run(READ_ALL).await, Ok(json!([{ "token": "hunter2" }, ["list"]])));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rest_goes_on_while_a_plugin_that_is_stuck_is_removed() {
    let setup = Setup::impatient("stuck-removed").await;
    setup.get_stuck().await;

    let install_another = setup.install_file(Script { id: "com.example.other", ..Script::default() });
    let (removed, ()) = soon(futures_util::future::join(setup.registry.remove(&plugin()), install_another)).await;

    removed.unwrap();

    assert_eq!(setup.registry.installed().len(), 1);
    assert!(setup.registry.plugin(&plugin()).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_is_stuck_does_not_keep_the_registry_open() {
    let setup = Setup::impatient("stuck-closed").await;
    setup.get_stuck().await;

    soon(setup.registry.close()).await;

    assert_eq!(setup.run("return 1").await, Err(CallError::Stopped(StopReason::Closed)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_gets_stuck_does_not_keep_the_next_look_waiting() {
    let setup = Setup::impatient("stuck-update").await;
    setup.publish(Script { version: "1.1.0", head: STUBBORN_LOOP, ..Script::default() }).await;

    let check = setup.check().await;
    let began = Instant::now();
    setup.install_file(Script { id: "com.example.other", ..Script::default() }).await;

    assert!(matches!(check, Err(RegistryError::Look(LookError::DoesNotStart(StopReason::Hung)))), "{check:?}");
    assert!(began.elapsed() < MAX_STOP_TIME);
    assert_eq!(setup.check().await.unwrap(), UpdateCheck::Refused);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_starts_once_too_many_plugins_got_stuck() {
    let setup = Setup::with_plugin("stuck-often").await;
    setup.run("return 1").await.unwrap();

    // Stand for threads that were given up: real ones would slow down the other tests.
    let mut lost = Vec::new();

    for _ in 0..3 {
        let mut permit = setup.registry.inner.living.look_permit().await.unwrap();
        permit.give_up();
        lost.push(permit);
    }

    let other = Script { id: "com.example.other", ..Script::default() }.to_string().into_bytes();
    let look = setup.registry.look_at_file("index.js".to_owned(), other).await;

    assert!(matches!(look, Err(LookError::DoesNotStart(StopReason::NoRoom))), "{look:?}");
    assert_eq!(setup.run("return 1").await, Ok(json!(1)), "what runs already goes on");

    setup.registry.inner.living.close(&plugin()).await;

    assert_eq!(setup.run("return 1").await, Err(CallError::Stopped(StopReason::NoRoom)));

    drop(lost);
    setup.registry.turn_off(&plugin()).await.unwrap();
    setup.registry.turn_on(&plugin()).await.unwrap();

    assert_eq!(setup.run("return 1").await, Ok(json!(1)));
}
