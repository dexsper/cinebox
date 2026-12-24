//! TMDB details for cards that are only an id, such as the ones plugins give.
//!
//! [`TmdbCards::visible()`] answers from memory and notes what is missing. After the screens are drawn, the missing
//! titles of that frame are looked up in the disk cache, then at TMDB. Nothing is queued between frames: a title that
//! waits for its turn is noted again by the next frame, or it is not on the screen any more.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use cinebox_core::{CacheHit, CatalogItem, Settings, Store, card_ttl};
use cinebox_tmdb::Error;
use egui::Context;
use egui_async::bind::ASYNC_RUNTIME;
use futures_util::FutureExt as _;
use tokio::task::JoinSet;
use tracing::{error, warn};

use super::jobs::{KeylessRefusal, TmdbCtx, cached_cards, load_card};
use super::settings_input::tmdb_key_problem;
use crate::app::nav::MediaRef;

/// Requests to TMDB at a time.
const MAX_REQUESTS: usize = 6;
/// Cards in memory. More stay only while they are on the screen.
const MAX_CARDS: usize = 2_000;
/// A title that failed to load is asked for again after this, and then after twice as long each time.
const FIRST_RETRY: Duration = Duration::from_secs(30);
/// The longest wait before a retry, and the wait after TMDB refused the key.
const MAX_RETRY: Duration = Duration::from_mins(15);

/// What is known of the TMDB titles that screens show by their id. Times are those of egui, in seconds.
#[derive(Debug)]
pub(crate) struct TmdbCards {
    cards: HashMap<MediaRef, Card>,

    /// On the screen in this frame with something left to ask for, in the order they were drawn.
    wanted: RefCell<Vec<MediaRef>>,

    frame: u64,

    /// TMDB refused the key, so no title is asked for before this.
    refused_until: f64,

    work: Work,
    db: Option<Arc<Store>>,
}

#[derive(Debug)]
struct Card {
    /// Stays while TMDB is asked for a newer one.
    item: Option<CatalogItem>,

    step: Step,

    /// In a row, at TMDB.
    failures: u32,

    last_seen: Cell<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// The disk or TMDB is about to answer.
    Waiting,

    /// TMDB is to be asked, though not before `after`.
    ToAsk { after: f64 },

    /// It is known, or TMDB has no such title.
    Done,
}

#[derive(Debug)]
enum Answer {
    Disk(Vec<(MediaRef, Option<CacheHit<CatalogItem>>)>),
    Tmdb(MediaRef, Result<CatalogItem, LookupError>),
}

#[derive(Debug, thiserror::Error)]
enum LookupError {
    #[error(transparent)]
    Tmdb(#[from] Error),

    #[error("the lookup broke off")]
    BrokeOff,
}

/// What a failed request says about the next one.
enum Failure {
    /// There is no such title.
    Missing,

    /// No title will load with these settings.
    Refused,

    /// It may load later.
    Passing,
}

/// Lookups under way. Dropping this ends them, and nobody hears their answers.
#[derive(Debug)]
struct Work {
    tasks: JoinSet<()>,
    requests: usize,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl TmdbCards {
    #[must_use]
    pub(crate) fn with_db(db: Option<Arc<Store>>) -> Self {
        Self {
            cards: HashMap::new(),
            wanted: RefCell::default(),
            frame: 0,
            refused_until: 0.0,
            work: Work::default(),
            db,
        }
    }

    /// The details of a card that is on the screen now. `None` while they are not known, and for good when TMDB lacks
    /// the title or there is no key: the caller then shows what the plugin gave.
    ///
    /// Call it on every frame for as long as the card is visible, and only then: this is also what gets it loaded.
    pub(crate) fn visible(&self, media: MediaRef) -> Option<&CatalogItem> {
        let Some(card) = self.cards.get(&media) else {
            self.wanted.borrow_mut().push(media);
            return None;
        };

        card.last_seen.set(self.frame);
        if matches!(card.step, Step::ToAsk { .. }) {
            self.wanted.borrow_mut().push(media);
        }

        card.item.as_ref()
    }

    /// What is known of a title now, whether it is on the screen or not. Loads nothing.
    #[must_use]
    pub(crate) fn known(&self, media: MediaRef) -> Option<&CatalogItem> {
        self.cards.get(&media)?.item.as_ref()
    }

    /// Whether a title that [`Self::visible`] does not know yet may be known in a moment. `false` once TMDB has failed
    /// to give it, though it is asked again later. Without a key nothing comes: that is for the caller to look at.
    #[must_use]
    pub(crate) fn is_awaited(&self, media: MediaRef) -> bool {
        let Some(card) = self.cards.get(&media) else { return true };

        match card.step {
            Step::Waiting => card.failures == 0,
            Step::ToAsk { .. } => card.failures == 0 && self.refused_until <= 0.0,
            Step::Done => false,
        }
    }

    /// Once a frame, before the screens: takes in what the disk and TMDB answered.
    pub(crate) fn poll(&mut self, ctx: &Context) {
        while let Some(answer) = self.work.next_answer() {
            match answer {
                Answer::Disk(found) => {
                    for (media, hit) in found {
                        self.take_cached(media, hit);
                    }
                }
                Answer::Tmdb(media, result) => self.take_loaded(media, result, time(ctx)),
            }
        }
    }

    /// Once a frame, after the screens: looks up what they missed. Asks for nothing without a key that TMDB may take.
    pub(crate) fn end_frame(&mut self, ctx: &Context, settings: &Settings, refusal: &KeylessRefusal) {
        let mut wanted = std::mem::take(self.wanted.get_mut());

        if !wanted.is_empty() && tmdb_key_problem(settings).is_none() {
            self.read_unknown(ctx, &wanted, settings.general.language.tmdb_code());
            self.ask_due(ctx, &wanted, || TmdbCtx::new(settings, refusal));
        }

        // Handed back for its memory.
        wanted.clear();
        *self.wanted.get_mut() = wanted;
        self.frame += 1;
    }

    /// Drops all that is known and all that is on its way, as after a change of the settings they came with.
    pub(crate) fn forget(&mut self) {
        *self = Self::with_db(self.db.take());
    }

    fn read_unknown(&mut self, ctx: &Context, wanted: &[MediaRef], language: &'static str) {
        let mut unknown = Vec::new();

        for media in wanted {
            let Entry::Vacant(place) = self.cards.entry(*media) else { continue };

            place.insert(Card::waiting(self.frame));
            unknown.push(*media);
        }

        if unknown.is_empty() {
            return;
        }

        self.drop_unseen();
        let db = self.db.clone();
        let broken = Answer::Disk(unknown.iter().map(|media| (*media, None)).collect());
        self.work.spawn(ctx, async move { Answer::Disk(cached_cards(db, language, unknown).await) }, broken);
    }

    fn ask_due(&mut self, ctx: &Context, wanted: &[MediaRef], tmdb: impl Fn() -> TmdbCtx) {
        if self.work.requests >= MAX_REQUESTS {
            return;
        }

        let now = time(ctx);
        if now < self.refused_until {
            return;
        }

        for media in wanted {
            if self.work.requests >= MAX_REQUESTS {
                return;
            }

            let Some(card) = self.cards.get_mut(media) else { continue };

            if !card.is_due(now) {
                continue;
            }

            card.step = Step::Waiting;
            self.work.ask(ctx, *media, load_card(tmdb(), *media, self.db.clone()));
        }
    }

    fn take_cached(&mut self, media: MediaRef, hit: Option<CacheHit<CatalogItem>>) {
        let Some(card) = self.cards.get_mut(&media) else { return };

        let is_fresh = hit.as_ref().is_some_and(|hit| hit.is_fresh(card_ttl(&hit.value)));
        card.step = if is_fresh { Step::Done } else { Step::ToAsk { after: 0.0 } };
        card.item = hit.map(|hit| hit.value);
    }

    fn take_loaded(&mut self, media: MediaRef, result: Result<CatalogItem, LookupError>, now: f64) {
        let Some(card) = self.cards.get_mut(&media) else { return };

        let error = match result {
            Ok(item) => {
                card.item = Some(item);
                card.step = Step::Done;
                return;
            }
            Err(error) => error,
        };

        warn!(%error, kind = ?media.kind, "tmdb card failed to load");

        match failure(&error) {
            Failure::Missing => card.step = Step::Done,
            Failure::Refused => {
                card.step = Step::ToAsk { after: 0.0 };
                self.refused_until = now + MAX_RETRY.as_secs_f64();
            }
            Failure::Passing => {
                card.step = Step::ToAsk { after: now + retry_delay(card.failures).as_secs_f64() };
                card.failures += 1;
            }
        }
    }

    /// The disk has them, so what comes back to the screen is soon there again.
    fn drop_unseen(&mut self) {
        if self.cards.len() <= MAX_CARDS {
            return;
        }

        let frame = self.frame;
        // One that an answer is on its way for would be asked for twice.
        self.cards.retain(|_, card| card.last_seen.get() == frame || card.step == Step::Waiting);
    }
}

impl Card {
    fn waiting(frame: u64) -> Self {
        Self { item: None, step: Step::Waiting, failures: 0, last_seen: Cell::new(frame) }
    }

    fn is_due(&self, now: f64) -> bool {
        match self.step {
            Step::ToAsk { after } => now >= after,
            Step::Waiting | Step::Done => false,
        }
    }
}

impl Work {
    fn ask<L>(&mut self, ctx: &Context, media: MediaRef, lookup: L)
    where
        L: Future<Output = Result<CatalogItem, Error>> + Send + 'static,
    {
        let answer = async move { Answer::Tmdb(media, lookup.await.map_err(LookupError::from)) };

        self.requests += 1;
        self.spawn(ctx, answer, Answer::Tmdb(media, Err(LookupError::BrokeOff)));
    }

    /// Gives `broken` in place of an answer that never comes because of a panic. Its titles would wait for ever
    /// otherwise, and a request would be on its way for ever.
    fn spawn(&mut self, ctx: &Context, answer: impl Future<Output = Answer> + Send + 'static, broken: Answer) {
        let ctx = ctx.clone();
        let tx = self.tx.clone();

        let task = async move {
            // What the lookup shares with others is made to outlive a panic: a pool of connections and a flag.
            let answer = AssertUnwindSafe(answer).catch_unwind().await.unwrap_or_else(|_| {
                error!("a tmdb card lookup broke off");
                broken
            });

            // Nobody waits for it any more, so there is nothing to repaint for.
            if tx.send(answer).is_err() {
                return;
            }

            ctx.request_repaint();
        };

        self.tasks.spawn_on(task, ASYNC_RUNTIME.handle());
    }

    fn next_answer(&mut self) -> Option<Answer> {
        // Tasks that ended stay in the set until they are joined.
        while self.tasks.try_join_next().is_some() {}

        let answer = self.rx.try_recv().ok()?;
        if matches!(answer, Answer::Tmdb(..)) {
            self.requests -= 1;
        }

        Some(answer)
    }
}

impl Default for Work {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();

        Self { tasks: JoinSet::new(), requests: 0, tx, rx }
    }
}

fn time(ctx: &Context) -> f64 {
    ctx.input(|input| input.time)
}

fn failure(error: &LookupError) -> Failure {
    let error = match error {
        LookupError::Tmdb(error) => error,
        LookupError::BrokeOff => return Failure::Passing,
    };

    match error {
        Error::Http(404) | Error::UnsupportedKind => Failure::Missing,
        Error::Unauthorized | Error::EmptyKey | Error::AccessToken | Error::InsecureProxy => Failure::Refused,
        Error::Request(_) | Error::Http(_) | Error::IncompletePayload | Error::Json(_) => Failure::Passing,
    }
}

fn retry_delay(failures: u32) -> Duration {
    let times = 2_u32.saturating_pow(failures);

    FIRST_RETRY.saturating_mul(times).min(MAX_RETRY)
}

#[cfg(test)]
mod tests {
    use cinebox_core::{MediaKind, SecretString, TmdbId, UiLanguage};
    use egui::RawInput;
    use httpmock::{Mock, MockServer};

    use super::*;
    use crate::services::db_block_on;

    const PATIENCE: Duration = Duration::from_secs(20);
    /// Nothing listens there.
    const NOWHERE: &str = "http://127.0.0.1:9";
    const HOUR: f64 = 3_600.0;

    /// A window that shows cards, with TMDB at an address of the test.
    struct Window {
        ctx: Context,
        cards: TmdbCards,
        settings: Settings,
        refusal: KeylessRefusal,
        time: f64,
        repaints: Receiver<()>,
        most_requests: usize,
    }

    impl Window {
        fn new(tmdb_url: &str, db: Option<Arc<Store>>) -> Self {
            let mut settings = Settings::default();
            settings.tmdb.api_key = SecretString::from("0123456789abcdef0123456789abcdef");
            tmdb_url.clone_into(&mut settings.tmdb.proxy_url);
            settings.general.use_system_proxy = false;
            settings.general.dns_bypass = false;

            let ctx = Context::default();
            let (tx, repaints) = mpsc::channel();
            ctx.set_request_repaint_callback(move |_| tx.send(()).unwrap_or_default());

            let mut window = Self {
                ctx,
                cards: TmdbCards::with_db(db),
                settings,
                refusal: KeylessRefusal::default(),
                time: 0.0,
                repaints,
                most_requests: 0,
            };
            // egui asks for a few frames of its own at the start.
            window.calm(&[]);

            window
        }

        /// The titles shown for `on_screen`.
        fn frame(&mut self, on_screen: &[MediaRef]) -> Vec<Option<String>> {
            let input = RawInput { time: Some(self.time), ..RawInput::default() };
            self.ctx.run_ui(input, |_| {}).textures_delta.clear();

            self.cards.poll(&self.ctx);
            let items = on_screen.iter().map(|media| self.cards.visible(*media));
            let titles = items.map(|item| item.map(|item| item.title.clone())).collect();
            self.cards.end_frame(&self.ctx, &self.settings, &self.refusal);
            self.most_requests = self.most_requests.max(self.cards.work.requests);

            titles
        }

        /// Draws a frame only when one is asked for, as the app does, until no answer is on its way.
        fn settle(&mut self, on_screen: &[MediaRef]) -> Vec<Option<String>> {
            loop {
                let titles = self.frame(on_screen);
                if !self.is_waiting() {
                    return titles;
                }

                self.repaints.recv_timeout(PATIENCE).expect("an answer asks for a frame");
            }
        }

        /// Draws frames for as long as one is asked for, which must not be for ever.
        fn calm(&mut self, on_screen: &[MediaRef]) {
            for _ in 0..10 {
                self.frame(on_screen);
                if self.repaints.try_iter().count() == 0 {
                    return;
                }
            }

            panic!("something keeps asking for frames");
        }

        fn is_waiting(&self) -> bool {
            self.cards.cards.values().any(|card| card.step == Step::Waiting)
        }
    }

    fn movie(id: u32) -> MediaRef {
        MediaRef { kind: MediaKind::Movie, id: TmdbId::new(id) }
    }

    fn item(title: &str) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(603),
            kind: MediaKind::Movie,
            title: title.to_owned(),
            year: Some(1999),
            vote: None,
            poster_path: None,
        }
    }

    fn body(id: u32, title: &str) -> String {
        format!(r#"{{"id":{id},"title":"{title}","release_date":"1999-03-31"}}"#)
    }

    fn serve<'server>(server: &'server MockServer, id: u32, title: &str) -> Mock<'server> {
        server.mock(|when, then| {
            when.path(format!("/3/movie/{id}"));
            then.status(200).body(body(id, title));
        })
    }

    fn fail(server: &MockServer, status: u16) -> Mock<'_> {
        server.mock(|when, then| {
            when.any_request();
            then.status(status);
        })
    }

    fn shown(title: &str) -> Vec<Option<String>> {
        vec![Some(title.to_owned())]
    }

    #[test]
    fn a_show_is_known_by_its_title_year_rating_and_poster() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.path("/3/tv/1396").query_param("language", "en-US").query_param_missing("append_to_response");
            then.status(200).body(
                r#"{"id":1396,"name":"Breaking Bad","first_air_date":"2008-01-20","vote_average":8.9,
                    "poster_path":"/bb.jpg","seasons":[{"id":1}]}"#,
            );
        });
        let mut window = Window::new(&server.base_url(), None);
        let show = MediaRef { kind: MediaKind::Tv, id: TmdbId::new(1396) };

        window.settle(&[show]);

        let expected = CatalogItem {
            id: TmdbId::new(1396),
            kind: MediaKind::Tv,
            title: String::from("Breaking Bad"),
            year: Some(2008),
            vote: Some(8.9),
            poster_path: Some(String::from("/bb.jpg")),
        };
        assert_eq!(window.cards.visible(show), Some(&expected));
    }

    #[test]
    fn a_title_on_two_shelves_is_asked_for_once() {
        let server = MockServer::start();
        let matrix = serve(&server, 603, "The Matrix");
        let mut window = Window::new(&server.base_url(), None);

        window.settle(&[movie(603), movie(603)]);
        window.time += HOUR;
        let titles = window.settle(&[movie(603), movie(603)]);

        assert_eq!(titles, [shown("The Matrix"), shown("The Matrix")].concat());
        assert_eq!(matrix.calls(), 1);
    }

    #[test]
    fn only_a_few_requests_go_out_at_a_time() {
        let server = MockServer::start();
        let titles: Vec<MediaRef> = (1..=20).map(movie).collect();
        for id in 1..=20 {
            serve(&server, id, "A film");
        }
        let mut window = Window::new(&server.base_url(), None);

        let shown = window.settle(&titles);

        assert!(shown.iter().all(Option::is_some));
        assert_eq!(window.most_requests, MAX_REQUESTS);
    }

    #[test]
    fn a_title_that_scrolled_away_leaves_its_turn_to_a_visible_one() {
        let server = MockServer::start();
        let ids: Vec<u32> = (1..).take(MAX_REQUESTS + 3).collect();
        let mocks: Vec<Mock<'_>> = ids.iter().map(|id| serve(&server, *id, "Gone")).collect();
        serve(&server, 603, "The Matrix");
        let mut window = Window::new(&server.base_url(), None);
        let first: Vec<MediaRef> = ids.iter().copied().map(movie).collect();
        while window.cards.work.requests < MAX_REQUESTS {
            window.frame(&first);
        }

        let titles = window.settle(&[movie(603)]);

        let calls: Vec<usize> = mocks.iter().map(Mock::calls).collect();
        assert_eq!(titles, shown("The Matrix"));
        assert_eq!(calls, [vec![1; MAX_REQUESTS], vec![0; 3]].concat());
    }

    #[test]
    fn a_missing_title_stays_missing() {
        let server = MockServer::start();
        let missing = fail(&server, 404);
        let mut window = Window::new(&server.base_url(), None);

        window.settle(&[movie(603)]);
        window.time += HOUR;
        let titles = window.settle(&[movie(603)]);

        assert_eq!(titles, [None]);
        assert_eq!(missing.calls(), 1);
    }

    #[test]
    fn an_unreachable_tmdb_is_tried_again_later() {
        let mut window = Window::new(NOWHERE, None);
        window.settle(&[movie(603)]);

        window.time += 1.0;
        window.frame(&[movie(603)]);
        assert!(!window.is_waiting());

        window.time += FIRST_RETRY.as_secs_f64();
        window.frame(&[movie(603)]);
        assert!(window.is_waiting());
    }

    #[test]
    fn a_title_loads_once_tmdb_recovers() {
        let server = MockServer::start();
        let mut broken = fail(&server, 503);
        let mut window = Window::new(&server.base_url(), None);
        window.settle(&[movie(603)]);
        assert_eq!(broken.calls(), 1);
        broken.delete();
        serve(&server, 603, "The Matrix");

        window.time += FIRST_RETRY.as_secs_f64();
        let titles = window.settle(&[movie(603)]);

        assert_eq!(titles, shown("The Matrix"));
    }

    #[test]
    fn a_lookup_that_panics_gives_its_turn_to_others() {
        let server = MockServer::start();
        serve(&server, 603, "The Matrix");
        let mut window = Window::new(&server.base_url(), None);
        for media in (1..).take(MAX_REQUESTS).map(movie) {
            window.cards.cards.insert(media, Card::waiting(0));
            window.cards.work.ask(&window.ctx, media, async { panic!("on purpose") });
        }

        let titles = window.settle(&[movie(603)]);

        assert_eq!(titles, shown("The Matrix"));
        assert_eq!(window.cards.work.requests, 0);
    }

    #[test]
    fn retries_become_rare() {
        let delays: Vec<u64> = (0..7).map(|failures| retry_delay(failures).as_secs()).collect();

        assert_eq!(delays, [30, 60, 120, 240, 480, 900, 900]);
        assert_eq!(retry_delay(u32::MAX), MAX_RETRY);
    }

    #[test]
    fn a_refused_key_stops_the_requests() {
        let server = MockServer::start();
        let refused = fail(&server, 401);
        let mut window = Window::new(&server.base_url(), None);
        let titles: Vec<MediaRef> = (1..=20).map(movie).collect();

        window.settle(&titles);
        window.time += 1.0;
        window.settle(&titles);

        assert!(refused.calls() <= MAX_REQUESTS);
    }

    #[test]
    fn a_proxy_that_wants_a_key_is_noted() {
        let server = MockServer::start();
        fail(&server, 401);
        let mut window = Window::new(&server.base_url(), None);
        window.settings.tmdb.keyless = true;

        window.settle(&[movie(603)]);

        assert!(window.refusal.take());
    }

    #[test]
    fn nothing_is_asked_without_a_key() {
        let server = MockServer::start();
        let any = fail(&server, 200);
        let db = Arc::new(db_block_on(Store::memory()).unwrap());
        let mut window = Window::new(&server.base_url(), Some(db));
        window.settings.tmdb.api_key = SecretString::default();

        for _ in 0..3 {
            window.frame(&[movie(603)]);
        }

        assert!(window.cards.work.tasks.is_empty());
        assert_eq!(any.calls(), 0);
    }

    #[test]
    fn a_late_answer_in_the_old_language_is_dropped() {
        let server = MockServer::start();
        let late = Duration::from_millis(300);
        let russian = server.mock(|when, then| {
            when.path("/3/movie/603").query_param("language", "ru-RU");
            then.status(200).body(body(603, "Матрица")).delay(late);
        });
        server.mock(|when, then| {
            when.path("/3/movie/603").query_param("language", "en-US");
            then.status(200).body(body(603, "The Matrix"));
        });
        let mut window = Window::new(&server.base_url(), None);
        window.settings.general.language = UiLanguage::Russian;
        while russian.calls() == 0 {
            window.frame(&[movie(603)]);
        }

        window.settings.general.language = UiLanguage::English;
        window.cards.forget();
        let titles = window.settle(&[movie(603)]);
        std::thread::sleep(late * 2);

        assert_eq!(titles, shown("The Matrix"));
        assert_eq!(window.frame(&[movie(603)]), shown("The Matrix"));
    }

    #[test]
    fn the_next_run_reads_the_disk() {
        let server = MockServer::start();
        let matrix = serve(&server, 603, "The Matrix");
        let db = Arc::new(db_block_on(Store::memory()).unwrap());
        Window::new(&server.base_url(), Some(Arc::clone(&db))).settle(&[movie(603)]);

        let mut next_run = Window::new(&server.base_url(), Some(db));
        let titles = next_run.settle(&[movie(603)]);

        assert_eq!(titles, shown("The Matrix"));
        assert_eq!(matrix.calls(), 1);
    }

    #[test]
    fn an_outdated_card_is_shown_until_a_newer_one_comes() {
        let server = MockServer::start();
        serve(&server, 603, "The Matrix");
        let mut window = Window::new(&server.base_url(), None);
        window.cards.cards.insert(movie(603), Card::waiting(0));
        window.cards.take_cached(movie(603), Some(CacheHit { value: item("The Matrix (old)"), fetched_at: 0 }));

        let at_first = window.frame(&[movie(603)]);
        let in_the_end = window.settle(&[movie(603)]);

        assert_eq!(at_first, shown("The Matrix (old)"));
        assert_eq!(in_the_end, shown("The Matrix"));
    }

    #[test]
    fn a_known_card_needs_no_work_and_no_repaint() {
        let server = MockServer::start();
        serve(&server, 603, "The Matrix");
        let mut window = Window::new(&server.base_url(), None);
        window.settle(&[movie(603)]);
        while !window.cards.work.tasks.is_empty() {
            window.frame(&[movie(603)]);
        }

        window.calm(&[movie(603)]);

        assert!(window.cards.work.tasks.is_empty());
    }

    #[test]
    fn a_screen_without_cards_needs_no_work_and_no_repaint() {
        let mut window = Window::new(NOWHERE, None);

        window.calm(&[]);

        assert!(window.cards.work.tasks.is_empty());
    }

    #[test]
    fn cards_off_the_screen_are_dropped_when_there_are_too_many() {
        let mut window = Window::new(NOWHERE, None);
        window.cards.refused_until = f64::INFINITY;
        let many: Vec<MediaRef> = (1..).take(MAX_CARDS).map(movie).collect();
        window.settle(&many);
        assert_eq!(window.cards.cards.len(), MAX_CARDS);

        window.frame(&[movie(1), movie(u32::MAX)]);

        assert_eq!(window.cards.cards.len(), 2);
    }
}
