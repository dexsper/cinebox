//! Cards the user keeps: what stays of them with the plugin and without it.

use cinebox_plugins::{Card, CardMark, Poster, Registry};

use crate::support::{
    DataFolder, FIRST_PAGE, Script, add_section, cards, films, install, install_section, is_in_database, run,
    script_id, shown,
};

const LIKED: CardMark = CardMark { status: None, is_liked: true };

/// A section whose only card has a poster with a token in its link and plays a file with one in it.
const CHANNEL: &str = "load: () => ({ items: [{
    id: 'news', title: 'News', poster: 'https://cdn.example.com/1.jpg?X-Plex-Token=hunter2',
    play: { file: { id: '1', title: 'Live', token: 'hunter2' } },
}] })";

async fn install_channel(folder: &DataFolder) -> (Registry, Card) {
    let registry = install_section(folder, CHANNEL).await;
    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    (registry, cards(page).remove(0))
}

/// Puts `card` into the lists and into the history.
async fn keep(registry: &Registry, card: &Card) {
    registry.set_card_mark(&script_id(), card, &LIKED).await.unwrap();
    registry.note_watched(&script_id(), card).await.unwrap();
}

/// The only card in the lists and the only one in the history.
async fn kept(registry: &Registry) -> [Card; 2] {
    let mut listed = registry.listed_cards().await.unwrap();
    let mut watched = registry.watched_cards(10).await.unwrap();

    assert_eq!((listed.len(), watched.len()), (1, 1));

    [listed.remove(0).card, watched.remove(0).card]
}

/// Without its plugin a card has only the hash of its poster, and nothing to play.
#[track_caller]
fn assert_outlived(cards: [Card; 2], before: &Card) {
    for card in cards {
        assert!(matches!(card.poster, Some(Poster::Kept(_))), "{:?}", card.poster);
        assert_eq!(card, Card { poster: card.poster.clone(), play: None, ..before.clone() });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn kept_cards_are_there_after_a_restart() {
    let folder = DataFolder::new("cards-restart");
    let (before_restart, card) = install_channel(&folder).await;
    keep(&before_restart, &card).await;
    before_restart.close().await;
    drop(before_restart);

    let registry = folder.open().await;

    assert_eq!(kept(&registry).await, [card.clone(), card]);
}

#[tokio::test(flavor = "multi_thread")]
async fn kept_cards_outlive_their_plugin_and_its_tokens_do_not() {
    let folder = DataFolder::new("cards-removed");
    let (registry, card) = install_channel(&folder).await;
    keep(&registry, &card).await;

    assert!(is_in_database(&folder, "hunter2"));

    registry.remove(&script_id()).await.unwrap();

    assert_outlived(kept(&registry).await, &card);
    assert!(!is_in_database(&folder, "hunter2"));
    assert!(!is_in_database(&folder, "cdn.example.com"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_kept_after_the_removal_does_not_bring_the_token_back() {
    let folder = DataFolder::new("cards-late");
    let (registry, card) = install_channel(&folder).await;
    registry.remove(&script_id()).await.unwrap();

    keep(&registry, &card).await;

    assert_outlived(kept(&registry).await, &card);
    assert!(!is_in_database(&folder, "hunter2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_poster_at_tmdb_outlives_the_plugin_without_its_query() {
    let folder = DataFolder::new("cards-tmdb-poster");
    let link = "https://image.tmdb.org/t/p/w500/a.jpg";
    let functions = format!("load: () => ({{ items: [{{ id: '1', title: 'A', poster: '{link}?token=hunter2' }}] }})");
    let registry = install_section(&folder, &functions).await;
    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();
    keep(&registry, &cards(page)[0]).await;

    registry.remove(&script_id()).await.unwrap();

    for card in kept(&registry).await {
        assert_eq!(card.poster.unwrap().link(), Some(link));
    }
    assert!(!is_in_database(&folder, "hunter2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_from_before_the_removal_does_not_bring_its_token_back_after_a_new_installation() {
    let folder = DataFolder::new("cards-other-code");
    let (registry, card) = install_channel(&folder).await;
    registry.remove(&script_id()).await.unwrap();
    install(&registry, Script::default()).await;

    keep(&registry, &card).await;

    assert!(!is_in_database(&folder, "hunter2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_from_before_the_removal_is_of_no_use_to_the_same_code_installed_again() {
    let folder = DataFolder::new("cards-same-code");
    let (registry, card) = install_channel(&folder).await;
    registry.remove(&script_id()).await.unwrap();
    add_section(&registry, CHANNEL).await;

    keep(&registry, &card).await;

    assert!(!shown(&registry).can_play(card.origin));
    assert!(!is_in_database(&folder, "hunter2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_card_gets_everything_back_from_a_second_installation() {
    let folder = DataFolder::new("cards-second");
    let (registry, card) = install_channel(&folder).await;
    keep(&registry, &card).await;
    registry.remove(&script_id()).await.unwrap();
    add_section(&registry, CHANNEL).await;
    let page = registry.load_section(&films(), &FIRST_PAGE).await.unwrap();

    keep(&registry, &cards(page)[0]).await;

    for kept in kept(&registry).await {
        assert!(shown(&registry).can_play(kept.origin));
        assert_eq!((kept.poster, kept.play), (card.poster.clone(), card.play.clone()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_plays_also_after_an_update() {
    let folder = DataFolder::new("cards-code");
    let (registry, card) = install_channel(&folder).await;

    assert!(shown(&registry).can_play(card.origin));

    install(&registry, Script { version: "1.1.0", ..Script::default() }).await;

    assert!(shown(&registry).can_play(card.origin));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_kept_after_the_old_code_is_gone_is_kept_whole() {
    let folder = DataFolder::new("cards-old-code");
    let (registry, card) = install_channel(&folder).await;
    install(&registry, Script { version: "1.1.0", ..Script::default() }).await;
    run(&registry, "return 1").await.unwrap();

    keep(&registry, &card).await;

    assert_eq!(kept(&registry).await, [card.clone(), card]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_changes_nothing_in_kept_cards() {
    let folder = DataFolder::new("cards-updated");
    let (registry, card) = install_channel(&folder).await;
    keep(&registry, &card).await;

    install(&registry, Script { version: "1.1.0", ..Script::default() }).await;

    assert_eq!(kept(&registry).await, [card.clone(), card]);
}
