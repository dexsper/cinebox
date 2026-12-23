//! Plugins that behave, hang, eat memory and wait, all in a real engine.

use std::collections::BTreeMap;
use std::time::Instant;

use httpmock::MockServer;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use super::*;
use crate::host::Services;
use crate::host::web::{Access, SharedNet, Web};
use crate::manifest::PluginId;
use crate::package::Files;
use crate::store::Store;

const LIMITS: Limits = Limits { busy: Duration::from_millis(300), memory_bytes: 16 * MEBIBYTE };
const PATIENT_LIMITS: Limits = Limits { busy: Duration::from_mins(5), ..LIMITS };
const CONFIG: &str = r#"{"language":"ru","settings":{"token":"hunter2"}}"#;
const POLL_PAUSE: Duration = Duration::from_millis(5);

/// The engine looks at no limit until it is through with them, which takes seconds: see `HANG_GRACE`.
const STUBBORN_LOOPS: [&str; 2] =
    ["Array.prototype.reverse.call({ length: 2e8 })", "Array.prototype.join.call({ length: 3e8 }, '')"];

fn plugin(head: &str, body: &str) -> String {
    format!(
        "import * as app from 'cinebox';\n\
         const {{ definePlugin, storage, settings, parseHtml, parseXml, tmdb, needsLogin }} = app;\n{head}\n\
         export default definePlugin({{ id: 'com.example.tv', api: 1, extensions: {{ sections: {body} }} }});"
    )
}

async fn build(source: &str) -> (Bundle, PluginId) {
    let files = Files::Unpacked(BTreeMap::from([("index.ts".to_owned(), source.to_owned())]));
    Bundle::build("index.ts".to_owned(), &files).await.unwrap()
}

fn permit() -> Permit {
    let place = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();

    Permit::new(place, LostThreads::default())
}

async fn start_bundle(bundle: Bundle, host: Host, limits: Limits) -> Result<Runner, StopReason> {
    host.set_secrets(vec!["hunter2".to_owned().into()]);

    let config = CONFIG.to_owned().into();
    let start = Start { bundle: Arc::new(bundle), host: Arc::new(host), config, limits };
    let (runner, _) = Runner::start(start, permit()).await?;

    Ok(runner)
}

async fn start_with(source: &str, services: Option<Services>) -> Result<Runner, StopReason> {
    let (bundle, id) = build(source).await;
    start_bundle(bundle, Host::new(id, services), LIMITS).await
}

async fn start(source: &str) -> Result<Runner, StopReason> {
    start_with(source, None).await
}

async fn start_patient(source: &str) -> Runner {
    let (bundle, id) = build(source).await;

    // The memory has to fill up before the plugin counts as hung, however slow the machine is.
    start_bundle(bundle, Host::new(id, None), PATIENT_LIMITS).await.unwrap()
}

async fn wait_until(is_true: impl Fn() -> bool) {
    let truth = async {
        while !is_true() {
            tokio::time::sleep(POLL_PAUSE).await;
        }
    };

    timeout(Duration::from_secs(60), truth).await.expect("the thread goes on");
}

async fn load_failure(source: &str) -> Failure {
    let Err(StopReason::Failed(failure)) = start(source).await else { panic!("the plugin must not load") };

    failure
}

async fn call_failure(runner: &Runner) -> Failure {
    let Err(CallError::Failed(failure)) = runner.call(&load("a")).await else { panic!("the call must fail") };

    failure
}

async fn services(servers: &[&MockServer]) -> Services {
    let own_servers = servers.iter().map(|server| (server.host(), server.port())).collect();
    let web = Web::new(SharedNet::default(), Access { hosts: Vec::new(), own_servers });

    Services { runtime: Handle::current(), web: Arc::new(web), store: Store::memory().await }
}

fn load(section: &str) -> Call {
    Call::new(Target::Load { section: section.to_owned() })
}

async fn answer_with(code: &str, services: Services) -> Result<Value, CallError> {
    let source = plugin("", &format!("{{ a: {{ load: async (options) => {{ {code} }} }} }}"));
    start_with(&source, Some(services)).await.unwrap().call(&load("a")).await
}

async fn answer(code: &str) -> Value {
    answer_with(code, services(&[]).await).await.unwrap()
}

#[tokio::test]
async fn calls_get_their_arguments_and_context() {
    let body = "{ a: { title: 'A', load({ page, signal }) { return [page, this.title, signal.aborted]; } } }";
    let runner = start(&plugin("", body)).await.unwrap();

    assert_eq!(runner.call(&load("a").option("page", 2)).await, Ok(json!([2, "A", false])));
}

#[tokio::test]
async fn the_subject_of_a_call_comes_before_its_options() {
    let source = "import { definePlugin } from 'cinebox';\n\
                  definePlugin({ id: 'a.a', api: 1, extensions: { sources: { hd: {\n\
                  match: async (title, { signal }) => title.year > 2000 && { data: title.name } } } } });";
    let runner = start(source).await.unwrap();
    let matching = |year: u32| {
        let target = Target::Match { source: "hd".to_owned() };
        Call::new(target).subject(json!({ "name": "Sintel", "year": year }))
    };

    assert_eq!(runner.call(&matching(2010)).await, Ok(json!({ "data": "Sintel" })));
    assert_eq!(runner.call(&matching(1999)).await, Ok(json!(false)));
}

#[tokio::test]
async fn an_endless_loop_is_stopped() {
    let nested = "while (true) { try { while (true) {} } catch {} }";
    let regex = "/(a+)+$/.test('a'.repeat(60) + 'b')";

    for body in ["while (true) {}", nested, regex] {
        let source = plugin("", &format!("{{ a: {{ load() {{ {body} }} }}, b: {{ load: () => 1 }} }}"));
        let runner = start(&source).await.unwrap();

        assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::Hung)), "{body}");
        assert_eq!(runner.call(&load("b")).await, Err(CallError::Stopped(StopReason::Hung)), "{body}");
        assert_eq!(runner.stop_reason(), Some(StopReason::Hung));
    }
}

#[tokio::test]
async fn an_answer_made_after_the_plugin_hung_does_not_count() {
    // `b` ends the wait of `a` right before it hangs, so `a` always answers later in that same tick.
    let body = "{ a: { load: () => new Promise((done) => (finish = done)) },\n\
                b: { load() { finish(1); while (true) {} } } }";
    let runner = start(&plugin("let finish;", body)).await.unwrap();

    let (waiting, endless) = (load("a"), load("b"));
    let (waited, looped) = futures_util::join!(runner.call(&waiting), runner.call(&endless));

    assert_eq!(waited, Err(CallError::Stopped(StopReason::Hung)));
    assert_eq!(looped, Err(CallError::Stopped(StopReason::Hung)));
    assert_eq!(runner.stop_reason(), Some(StopReason::Hung));
}

#[tokio::test]
async fn an_endless_chain_of_promises_is_stopped() {
    let runner = start(&plugin("", "{ a: { async load() { while (true) await null; } } }")).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::Hung)));
}

#[tokio::test]
async fn an_endless_chain_of_promises_that_grows_runs_out_of_memory() {
    // Every link keeps a megabyte, so the one that does not fit leaves enough memory to make an error. Small links fill
    // it to the last byte, and then the engine can only throw `null`, which looks like an error of the plugin.
    let head = "const kept = [];
                const grow = () => { kept.push(new Uint8Array(2 ** 20)); return Promise.resolve().then(grow); };";
    let runner = start_patient(&plugin(head, "{ a: { load: grow } }")).await;

    assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::OutOfMemory)));
    assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::OutOfMemory)));
}

#[tokio::test]
async fn a_loop_while_loading_is_stopped() {
    assert_eq!(start(&plugin("while (true) {}", "{}")).await.unwrap_err(), StopReason::Hung);
}

#[tokio::test]
async fn a_long_wait_is_not_a_hang() {
    let wait = LIMITS.busy.as_millis() * 3;
    let source = plugin("", &format!("{{ a: {{ load: () => new Promise((done) => setTimeout(done, {wait}, 1)) }} }}"));
    let runner = start(&source).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Ok(json!(1)));
    assert_eq!(runner.stop_reason(), None);
}

#[tokio::test]
async fn a_plugin_that_eats_memory_is_stopped() {
    let many_arrays = "const all = []; while (true) all.push(new Uint8Array(2 ** 20));";
    let one_big_array = "new Uint8Array(2 ** 30)";

    for body in [many_arrays, one_big_array] {
        let runner = start_patient(&plugin("", &format!("{{ a: {{ load() {{ {body} }} }} }}"))).await;

        assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::OutOfMemory)), "{body}");
        assert_eq!(runner.ended().await, StopReason::OutOfMemory);
    }
}

#[tokio::test]
async fn deep_recursion_is_an_ordinary_error() {
    let source = plugin("const f = (n) => f(n + 1) + 1;", "{ a: { load: () => f(0) }, b: { load: () => 1 } }");
    let runner = start(&source).await.unwrap();

    assert!(matches!(runner.call(&load("a")).await, Err(CallError::Failed(_))));
    assert_eq!(runner.call(&load("b")).await, Ok(json!(1)));
}

#[tokio::test]
async fn errors_point_into_the_authors_file_without_secrets() {
    let source = "import { definePlugin, settings } from 'cinebox';\ninterface Options {\n  page: number;\n}\n\
                  const fail = (options: Options) => {\n  throw new TypeError(`bad ${settings.token}`);\n};\n\
                  definePlugin({ id: 'a.a', api: 1, extensions: { sections: { a: { load: fail } } } });";
    let runner = start(source).await.unwrap();

    let failure = call_failure(&runner).await;

    assert!(failure.to_string().starts_with("TypeError: bad *** (index.ts:6:"));
    assert_eq!(failure.at.map(|at| (at.file, at.line)), Some(("index.ts".to_owned(), 6)));
}

#[tokio::test]
async fn the_name_of_an_error_is_short_and_has_no_secrets() {
    let load = "async load() { throw Object.assign(new Error(''), { name: settings.token + 'x'.repeat(2e6) }); }";
    let runner = start(&plugin("", &format!("{{ a: {{ {load} }} }}"))).await.unwrap();

    assert_eq!(call_failure(&runner).await.name, format!("***{}", "x".repeat(61)));
}

#[tokio::test]
async fn a_plugin_can_ask_for_a_login() {
    let runner = start(&plugin("", "{ a: { load() { throw needsLogin('no token'); } } }")).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Err(CallError::NeedsLogin("no token".to_owned())));
}

#[tokio::test]
async fn a_thrown_text_is_the_message() {
    let runner = start(&plugin("", "{ a: { load() { throw 'text'; } } }")).await.unwrap();

    assert_eq!(call_failure(&runner).await.message, "text");
}

#[tokio::test]
async fn a_call_to_a_missing_section_fails() {
    let runner = start(&plugin("", "{ b: { load: () => 1 } }")).await.unwrap();

    assert!(matches!(runner.call(&load("a")).await, Err(CallError::Failed(_))));
}

#[tokio::test]
async fn an_error_while_loading_names_its_place() {
    let failure = load_failure(&plugin("null.x;", "{}")).await;

    assert_eq!(failure.at.map(|at| at.line), Some(3));
}

#[tokio::test]
async fn importing_what_the_api_lacks_names_it() {
    let source = "import { nothing } from 'cinebox';\ndefinePlugin({ id: 'a.a', api: 1, nothing });";
    let failure = load_failure(source).await;

    assert!(failure.message.contains("nothing"), "{}", failure.message);
}

#[tokio::test]
async fn errors_outside_of_calls_do_not_end_the_plugin() {
    let head = "queueMicrotask(() => { throw new Error('1'); });\nsetTimeout(() => { throw new Error('2'); });\n\
                Promise.reject(new Error('3'));";
    let source = plugin(head, "{ a: { load: () => new Promise((done) => setTimeout(done, 20, 1)) } }");
    let runner = start(&source).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Ok(json!(1)));
}

#[tokio::test]
async fn a_late_call_is_cancelled_with_its_requests() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.path("/slow");
            then.status(200).delay(Duration::from_secs(20));
        })
        .await;

    let head = format!("let seen = [];\nconst url = '{}';", server.url("/slow"));
    let body = "{ a: { async load({ signal }) { signal.addEventListener('abort', () => seen.push('signal'));\n\
                try { await fetch(url); } catch (error) { seen.push(error.name); } } },\n\
                b: { load: () => new Promise((done) => setTimeout(done, 50, seen)) } }";
    let runner = start_with(&plugin(&head, body), Some(services(&[&server]).await)).await.unwrap();

    let began = Instant::now();
    let late = runner.call(&load("a").timeout(Duration::from_millis(200))).await;

    assert_eq!(late, Err(CallError::TimedOut));
    assert_eq!(runner.call(&load("b")).await, Ok(json!(["signal", "AbortError"])));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_request_two_calls_wait_for_survives_one_of_them() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.path("/slow");
            then.status(200).body("ok").delay(Duration::from_millis(600));
        })
        .await;

    let head = format!("const url = '{}';", server.url("/slow"));
    let body = "{ a: { load: () => new Promise(() => {}) }, b: { load: async () => (await fetch(url)).text() } }";
    let runner = start_with(&plugin(&head, body), Some(services(&[&server]).await)).await.unwrap();

    let (impatient, patient) = (load("a").timeout(Duration::from_millis(200)), load("b"));
    let (first, second) = futures_util::join!(runner.call(&impatient), runner.call(&patient));

    assert_eq!((first, second), (Err(CallError::TimedOut), Ok(json!("ok"))));
}

#[tokio::test]
async fn dropping_the_runner_ends_a_busy_thread() {
    let source = plugin("", "{ a: { load() { while (true) {} } } }");
    let runner = start(&source).await.unwrap();
    let thread = Arc::clone(&runner.thread);
    let late = runner.call(&load("a").timeout(Duration::from_millis(20))).await;
    drop(runner);

    // The other owner is the thread itself, as long as it runs.
    wait_until(|| Arc::strong_count(&thread) == 1).await;

    assert_eq!(late, Err(CallError::TimedOut));
    assert_eq!(thread.stop_reason(), Some(StopReason::Closed));
}

#[tokio::test]
async fn giving_up_on_a_start_ends_a_thread_that_waits() {
    let (bundle, id) = build(&plugin("await new Promise(() => {});", "{}")).await;
    let places = Arc::new(Semaphore::new(1));
    let lost_threads = LostThreads::default();
    let permit = Permit::new(Arc::clone(&places).try_acquire_owned().unwrap(), lost_threads.clone());
    let (bundle, host) = (Arc::new(bundle), Arc::new(Host::new(id, None)));
    let start = Start { bundle, host, config: CONFIG.to_owned().into(), limits: LIMITS };

    let given_up = timeout(Duration::from_millis(100), Runner::start(start, permit)).await;
    let given_back = timeout(Duration::from_secs(10), places.acquire()).await;

    assert!(given_up.is_err());
    assert!(given_back.is_ok());

    wait_until(|| lost_threads.count() == 0).await;
}

/// Calls `body`, which nothing can interrupt, and waits until its thread is through with it.
async fn give_up_on(body: &str) {
    let (bundle, id) = build(&plugin("", &format!("{{ a: {{ load: () => {body} }} }}"))).await;
    let places = Arc::new(Semaphore::new(1));
    let lost_threads = LostThreads::default();
    let permit = Permit::new(Arc::clone(&places).try_acquire_owned().unwrap(), lost_threads.clone());
    let (bundle, host) = (Arc::new(bundle), Arc::new(Host::new(id, None)));
    let start = Start { bundle, host, config: CONFIG.to_owned().into(), limits: LIMITS };
    let (runner, _) = Runner::start(start, permit).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Err(CallError::Stopped(StopReason::Hung)), "{body}");
    assert_eq!(runner.stop_reason(), Some(StopReason::Hung), "{body}");
    assert_eq!((places.available_permits(), lost_threads.count()), (1, 1), "{body}");

    wait_until(|| lost_threads.count() == 0).await;
}

#[tokio::test]
async fn a_call_that_nothing_can_interrupt_is_given_up() {
    let [reverse, join] = STUBBORN_LOOPS;

    futures_util::join!(give_up_on(reverse), give_up_on(join));
}

#[tokio::test]
async fn nothing_is_reached_while_the_plugin_only_loads() {
    let failure = load_failure(&plugin("const page = await fetch('https://example.com/');", "{}")).await;

    assert!(failure.message.contains("only loading"), "{}", failure.message);
}

#[tokio::test]
async fn settings_and_language_change_in_place() {
    let source = plugin("", "{ a: { load: () => [app.language, settings] } }");
    let runner = start(&source).await.unwrap();

    assert_eq!(runner.call(&load("a")).await, Ok(json!(["ru", { "token": "hunter2" }])));

    runner.configure(r#"{"language":"uk","settings":{"hd":true}}"#.to_owned().into());

    assert_eq!(runner.call(&load("a")).await, Ok(json!(["uk", { "hd": true }])));
}

#[tokio::test]
async fn requests_and_answers_look_like_in_a_browser() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method("POST").path("/form").header("content-type", "application/x-www-form-urlencoded;charset=UTF-8");
            then.status(201).header("Content-Type", "text/html; charset=windows-1251").body([0xcf, 0xf0]);
        })
        .await;
    server
        .mock_async(|when, then| {
            when.path("/json").header("x-a", "1");
            then.status(404).header("set-cookie", "a=1").header("set-cookie", "b=2").body(r#"{"a":[1]}"#);
        })
        .await;

    let code = format!(
        "const base = '{}';
         const form = await fetch(base + '/form', {{ method: 'post', body: new URLSearchParams({{ q: 'a b' }}) }});
         const answer = await fetch(new URL('/json', base), {{ headers: {{ 'X-A': 1 }} }});
         const failed = await fetch('https://other.com/').catch((error) => `${{error}}`);
         const cookies = answer.headers.getSetCookie();
         return [form.status, form.ok, await form.text(), answer.ok, cookies, await answer.json(), failed];",
        server.base_url()
    );
    let expected = json!([
        201, true, "Пр", false, ["a=1", "b=2"], { "a": [1] }, "TypeError: other.com is not in the plugin's `hosts`",
    ]);

    assert_eq!(answer_with(&code, services(&[&server]).await).await, Ok(expected));
}

#[tokio::test]
async fn an_aborted_fetch_rejects_with_the_reason() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.path("/slow");
            then.status(200).delay(Duration::from_secs(20));
        })
        .await;

    let code = format!(
        "const names = [];
         const url = '{}';
         await fetch(url, {{ signal: AbortSignal.timeout(20) }}).catch((error) => names.push(error.name));
         await fetch(url, {{ signal: AbortSignal.abort() }}).catch((error) => names.push(error.name));
         const controller = new AbortController();
         setTimeout(() => controller.abort('mine'), 20);
         await fetch(url, {{ signal: AbortSignal.any([controller.signal]) }}).catch((error) => names.push(error));
         return names;",
        server.url("/slow")
    );

    let names = answer_with(&code, services(&[&server]).await).await;

    assert_eq!(names, Ok(json!(["TimeoutError", "AbortError", "mine"])));
}

#[tokio::test]
async fn storage_keeps_json_values() {
    let code = "await storage.set('a', { list: [1, null] });
                await storage.set('b', 'text');
                await storage.remove('b');
                return [await storage.get('a'), (await storage.get('b')) === undefined, await storage.keys()];";

    assert_eq!(answer(code).await, json!([{ "list": [1, null] }, true, ["a"]]));
}

#[tokio::test]
async fn storage_has_a_limit() {
    let code = "const refused = await storage.set('a', 'x'.repeat(5 * 1024 * 1024)).catch((error) => error.message);
                return [refused, await storage.keys()];";

    assert_eq!(answer(code).await, json!(["the plugin has used its 5 MB of storage", []]));
}

#[tokio::test]
async fn urls_work_as_in_a_browser() {
    let code = "const url = new URL('../b?x=1&x=2#h', 'https://user@example.com:8080/a/c/');
                url.searchParams.append('y', 'a b');
                url.searchParams.set('x', '3');
                url.pathname = '/new';
                url.port = 'zero';
                const parts = [url.href, url.origin, url.host, url.hash, String(url.searchParams)];
                url.search = '?z=1';
                return [...parts, [...url.searchParams], URL.canParse('nope'), JSON.stringify({ url })];";

    let expected = json!([
        "https://user@example.com:8080/new?x=3&y=a+b#h",
        "https://example.com:8080",
        "example.com:8080",
        "#h",
        "x=3&y=a+b",
        [["z", "1"]],
        false,
        r#"{"url":"https://user@example.com:8080/new?z=1#h"}"#,
    ]);

    assert_eq!(answer(code).await, expected);
}

#[tokio::test]
async fn documents_are_parsed() {
    let code = "const page = parseHtml('<ul><li class=a>One</li><li data-id=2>Two</li></ul>');
                const [first, second] = page.querySelectorAll('li');
                const feed = parseXml('<rss version=\"2.0\"><item>1</item></rss>');
                return [first.textContent, second.getAttribute('data-id'), first.nextElementSibling.textContent,
                    first.closest('ul').children.length, first.matches('.a'), page.querySelector('b'),
                    first.attributes, feed.children[0].text, feed.attributes.version];";

    assert_eq!(answer(code).await, json!(["One", "2", "Two", 2, true, null, { "class": "a" }, "1", "2.0"]));
}

#[tokio::test]
async fn bytes_and_ciphers_are_there() {
    let code = "const { hash, hmac, aes, hex, base64 } = app;
                const secrets = { key: '0123456789abcdef', iv: new Uint8Array(16) };
                const hidden = aes.encrypt('secret', secrets);
                const wrong = (() => { try { return hash('crc', ''); } catch (error) { return error.name; } })();
                return [hex.encode(hash('md5', 'abc')), hmac('sha256', 'k', 'd').length, hidden.length,
                    new TextDecoder().decode(aes.decrypt(hidden, secrets)), base64.encode('ab?>', { url: true }),
                    new TextDecoder().decode(base64.decode('YWI/Pg==')), atob(btoa('x')), wrong,
                    new TextDecoder('windows-1251').decode(new Uint8Array([0xcf]).buffer)];";

    let md5 = "900150983cd24fb0d6963f7d28e17f72";
    let expected = json!([md5, 32, 16, "secret", "YWI_Pg", "ab?>", "x", "TypeError", "П"]);

    assert_eq!(answer(code).await, expected);
}

#[tokio::test]
async fn cards_of_known_titles_are_made() {
    let code = "return [tmdb.movie(603), tmdb.tv(1399, { title: 'GoT' })];";
    let expected = json!([
        { "tmdb": { "kind": "movie", "id": 603 } },
        { "title": "GoT", "tmdb": { "kind": "tv", "id": 1399 } },
    ]);

    assert_eq!(answer(code).await, expected);
}

#[tokio::test]
async fn timers_can_be_stopped_and_repeated() {
    let code = "let ticks = 0;
                clearTimeout(setTimeout(() => (ticks += 100), 5));
                await new Promise((done) => {
                    const tick = () => { ticks += 1; if (ticks === 3) { clearInterval(timer); done(); } };
                    const timer = setInterval(tick, 5);
                });
                await new Promise((done) => setTimeout(done, 30));
                return ticks;";

    assert_eq!(answer(code).await, json!(3));
}

#[tokio::test]
async fn what_comes_in_later_versions_can_be_imported() {
    let source = "import { definePlugin, Page, signal } from 'cinebox';\n\
                  definePlugin({ id: 'a.a', api: 1, extensions: { sections: { a: { load: () => signal(1) } } } });";
    let runner = start(source).await.unwrap();

    assert_eq!(call_failure(&runner).await.message, "signal is not supported by this version of Cinebox yet");
}

async fn start_edited(edit: impl FnOnce(&mut Value)) -> Result<Runner, StopReason> {
    let (bundle, id) = build(&plugin("", "{}")).await;

    // The compiler refuses such plugins before the engine has to, so the change is made behind its back.
    let mut stored = serde_json::to_value(&bundle).unwrap();
    edit(&mut stored);

    start_bundle(serde_json::from_value(stored).unwrap(), Host::new(id, None), LIMITS).await
}

#[tokio::test]
async fn built_in_modules_are_refused_to_static_imports() {
    let imports = [
        "import { native } from 'cinebox:native';",
        "import * as bridge from 'cinebox:bridge';",
        "import 'cinebox:web';",
        "export { native } from 'cinebox:native';",
        "export * from 'cinebox:api/settings';",
        "export * as url from 'cinebox:web/url';",
    ];

    for import in imports {
        let started = start_edited(|stored| stored["files"]["index.ts"]["module"]["code"] = json!(import)).await;
        let Err(StopReason::Failed(failure)) = started else { panic!("{import} must fail") };

        assert!(failure.message.starts_with("Error resolving module 'cinebox:"), "{import} {}", failure.message);
    }
}

#[tokio::test]
async fn a_file_named_like_a_built_in_module_has_no_rights() {
    for name in ["cinebox", "cinebox:bridge"] {
        let rename = |stored: &mut Value| {
            let mut file = stored["files"]["index.ts"].take();
            file["module"]["code"] = json!("import { native } from 'cinebox:native';");
            stored["files"] = json!({ name: file });
            stored["entry"] = json!(name);
        };

        let Err(StopReason::Failed(failure)) = start_edited(rename).await else { panic!("{name} must fail") };

        assert!(failure.message.starts_with("Error resolving module 'cinebox:"), "{name} {}", failure.message);
    }
}

#[tokio::test]
async fn built_in_modules_are_refused_to_computed_imports() {
    let code = "const attempts = {
                    plain: (name) => import(name),
                    relative: (name) => import('./' + name),
                    attributes: (name) => import(name, { with: { type: 'js' } }),
                    eval: (name) => (0, eval)(`import('${name}')`),
                    function: (name) => new Function('name', 'return import(name)')(name),
                    timer: (name) => new Promise((resolve, reject) => {
                        globalThis.settle = { resolve, reject };
                        setTimeout(eval, 0, `import('${name}').then(settle.resolve, settle.reject)`);
                    }),
                };
                const names = ['cinebox:native', 'cinebox:bridge', 'cinebox:web/url', 'cinebox:api/settings'];
                const opened = [];

                for (const [how, attempt] of Object.entries(attempts)) {
                    for (const name of names) {
                        await attempt(name).then(() => opened.push([how, name]), () => {});
                    }
                }

                return [opened, (await import('cinebox')) === app, Object.keys(import.meta)];";

    assert_eq!(answer(code).await, json!([[], true, []]));
}

#[tokio::test]
async fn the_api_never_gets_a_second_copy() {
    let code = "const copy = (name) => import(name, { with: { type: 'json' } });
                return copy('cinebox').then(() => 'copied', (error) => error.message);";

    assert_eq!(answer(code).await, json!("Error loading module 'cinebox'"));
}

#[tokio::test]
async fn nothing_a_plugin_can_reach_leads_to_the_functions_of_the_app() {
    // Functions made in Rust are the only ones without a `name` of their own.
    let code = "const callers = [];
                Error.prepareStackTrace = (_error, sites) => callers.push(...sites.map((site) => site.getFunction()));
                new Error();
                await new Promise((done) => setTimeout(() => done(new Error()), 0));
                const controller = new AbortController();
                controller.signal.addEventListener('abort', () => new Error());
                controller.abort();
                try { parseHtml('<p>').querySelector('['); } catch {}
                try { new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array([255])); } catch {}
                Error.prepareStackTrace = undefined;

                const queue = [globalThis, app, import.meta, ...callers, controller, new URL('https://a.com')];
                const seen = new Set();

                for (const value of queue) {
                    if (Object(value) !== value || seen.has(value)) continue;

                    seen.add(value);
                    queue.push(Object.getPrototypeOf(value));

                    for (const key of Reflect.ownKeys(value)) {
                        const field = Object.getOwnPropertyDescriptor(value, key);
                        queue.push(field.value, field.get, field.set);
                    }
                }

                const functions = [...seen].filter((value) => typeof value === 'function');
                const nameless = functions.filter((value) => !Object.hasOwn(value, 'name'));
                const isCaller = (name) => callers.some((caller) => caller?.name === name);
                const internal = ['invoke', 'fire', 'callListener'].map(isCaller);
                return [internal, functions.length > 100, nameless.length];";

    assert_eq!(answer(code).await, json!([[true, true, true], true, 0]));
}
