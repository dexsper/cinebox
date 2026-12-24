//! Sections as the app gets them: what a plugin hears, and what is made of its answers.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cinebox_plugins::{Call, CallError, CardId, Filters, Poster, SectionRequest, Target};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::support::{DataFolder, FIRST_PAGE, Script, cards, films, install, install_section, run, script_id, shown};

/// Counts what the crate writes to the log.
#[derive(Clone, Default)]
struct Lines(Arc<AtomicUsize>);

impl Subscriber for Lines {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("cinebox_plugins")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_section_hears_the_page_and_the_filter() {
    let folder = DataFolder::new("section-request");
    let functions = "load: ({ page, filter }) => ({ items: [{ id: `${page} ${filter.genre}`, title: 'Heard' }] })";
    let registry = install_section(&folder, functions).await;
    let filter = BTreeMap::from([("genre".to_owned(), "news".to_owned())]);

    let page = registry.load_section(&films(), &SectionRequest { page: 2, filter }).await.unwrap();

    assert_eq!(cards(page)[0].id, CardId::Own("2 news".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn posters_are_kept_only_where_the_plugin_may_go() {
    let folder = DataFolder::new("section-posters");
    let functions = "load: () => {
        const hosts = ['cdn.example.com', 'image.tmdb.org', '192.168.1.5:8096', 'a.com', '192.168.1.6'];

        return { items: hosts.map((host) => ({ id: host, title: host, poster: `http://${host}/1.jpg` })) };
    }";
    let registry = install_section(&folder, functions).await;
    registry.set_setting(&script_id(), "server", "http://192.168.1.5:8096".into()).await.unwrap();

    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    let posters: Vec<Option<Poster>> = cards(page).into_iter().map(|card| card.poster).collect();
    let kept = |host: &str| Poster::parse(&format!("http://{host}/1.jpg"));
    assert_eq!(posters, [kept("cdn.example.com"), kept("image.tmdb.org"), kept("192.168.1.5:8096"), None, None]);
}

#[tokio::test(flavor = "multi_thread")]
async fn posters_out_of_reach_take_one_line_of_the_log() {
    let folder = DataFolder::new("section-log");
    let functions = "load: () => ({ items: Array.from({ length: 1000 }, (_, index) => ({
        id: `${index}`, title: 'News', poster: `https://host-${index}.example.org/1.jpg`,
    })) })";
    let registry = install_section(&folder, functions).await;

    let lines = Lines::default();
    let log = tracing::subscriber::set_default(lines.clone());

    // Another test may be the first to write the line, where nobody listens, and `tracing` remembers that for all
    // threads until it is told to look again. Before there is a subscriber it does not know the line at all.
    registry.load_section(&films(), &FIRST_PAGE).await.unwrap();
    tracing::callsite::rebuild_interest_cache();
    lines.0.store(0, Ordering::Relaxed);

    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    drop(log);
    assert!(cards(page).iter().all(|card| card.poster.is_none()));
    assert_eq!(lines.0.load(Ordering::Relaxed), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_plays_from_the_only_source() {
    let folder = DataFolder::new("section-play");
    let functions = "load: () => ({ items: [{ id: '1', title: 'News', play: { file: { id: '1', title: 'Live' } } }] })";
    let registry = install_section(&folder, functions).await;

    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    assert_eq!(cards(page)[0].play.as_ref().unwrap().source, "hd");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_page_is_the_last_error_of_the_plugin() {
    let folder = DataFolder::new("section-wrong");
    let registry = install_section(&folder, "load: () => ({ items: [{ id: '1' }] })").await;

    let error = registry.load_section(&films(), &FIRST_PAGE).await.unwrap_err();

    assert_eq!(error.to_string(), "the plugin gave a wrong page of cards: `items`: entry 0: `title` is missing");
    assert_eq!(shown(&registry).last_error(), Some(&error));
}

#[tokio::test(flavor = "multi_thread")]
async fn filters_are_computed_by_the_plugin() {
    let folder = DataFolder::new("section-filters");
    let functions = "load: () => ({ items: [] }),
                     filters: async () => [{ id: 'genre', title: 'Genre', options: [{ id: '7', title: 'News' }] }]";
    let registry = install_section(&folder, functions).await;

    let filters = registry.section_filters(&films()).await.unwrap();

    assert_eq!(shown(&registry).manifest().sections[0].filters, Filters::Computed);
    assert_eq!((filters[0].id.as_str(), filters[0].options[0].id.as_str()), ("genre", "7"));
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_filters_are_the_last_error_of_the_plugin() {
    let folder = DataFolder::new("section-wrong-filters");
    let functions = "load: () => ({ items: [] }), filters: () => [{ id: 'genre', titel: 'Genre', options: [] }]";
    let registry = install_section(&folder, functions).await;

    let error = registry.section_filters(&films()).await.unwrap_err();

    let CallError::WrongAnswer { what, reason } = &error else { panic!("the filters must be refused") };
    assert_eq!(*what, "list of filters");
    assert_eq!(reason, "unknown field `filters.0.titel`, did you mean `title`?");
    assert_eq!(shown(&registry).last_error(), Some(&error));
}

#[tokio::test(flavor = "multi_thread")]
async fn filters_with_one_id_are_refused() {
    let folder = DataFolder::new("section-same-filters");
    let functions = "load: () => ({ items: [] }),
                     filters: () => ['Genre', 'Country'].map((title) => ({ id: 'same', title, options: [] }))";
    let registry = install_section(&folder, functions).await;

    let error = registry.section_filters(&films()).await.unwrap_err();

    let expected = "the plugin gave a wrong list of filters: `filters.1.id`: another entry has the same `id`";
    assert_eq!(error.to_string(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_only_ran_answers_as_before() {
    let folder = DataFolder::new("answers-kept");
    let registry = install_section(&folder, "load: () => ({ items: [] })").await;
    let before = shown(&registry);

    registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    assert!(shown(&registry).answers_as(&before));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_setting_makes_the_answers_of_a_plugin_old() {
    let folder = DataFolder::new("answers-setting");
    let registry = install_section(&folder, "load: () => ({ items: [] })").await;
    let before = (registry.revision(), shown(&registry));

    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();

    assert_ne!(registry.revision(), before.0);
    assert!(!shown(&registry).answers_as(&before.1));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_code_installed_again_makes_the_answers_of_a_plugin_old() {
    let folder = DataFolder::new("answers-again");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    let before = (registry.revision(), shown(&registry));

    install(&registry, Script::default()).await;

    assert_ne!(registry.revision(), before.0);
    assert!(!shown(&registry).answers_as(&before.1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_makes_the_answers_of_a_plugin_old_also_for_the_same_code() {
    let folder = DataFolder::new("answers-removed");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    let before = shown(&registry);

    registry.remove(&script_id()).await.unwrap();
    install(&registry, Script::default()).await;

    assert!(!shown(&registry).answers_as(&before));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_makes_the_answers_of_a_plugin_old() {
    let folder = DataFolder::new("answers-login");
    let registry = folder.open().await;
    let fields = "settings: { login: { type: 'action', title: 'Log in', run: () => storage.set('token', 'x') } },";
    install(&registry, Script { fields, ..Script::default() }).await;
    let login = Call::new(Target::Action { setting: "login".to_owned() });
    run(&registry, "return 1").await.unwrap();
    let before = (registry.revision(), shown(&registry));

    registry.call(&script_id(), &login).await.unwrap();

    assert_ne!(registry.revision(), before.0);
    assert!(!shown(&registry).answers_as(&before.1));
}
