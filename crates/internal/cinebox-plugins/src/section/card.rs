//! A tile of a section: a title of TMDB, or something only its plugin knows.

use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::poster::Poster;
use super::{MAX_ID_CHARS, MAX_TEXT_CHARS};
use crate::answer::{Field, Mistake, read_address, read_object, take};
use crate::manifest::Source;
use crate::registry::Origin;
use crate::source::{SourceFile, read_file};

const MAX_ADDRESS_CHARS: usize = 4_000;

/// For a file in the database. A plugin needs an address and a few ids in it.
const MAX_KEPT_FILE_BYTES: usize = 16 * 1_024;

/// Its JSON is for the database of the app and is not what a plugin gives.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: CardId,

    /// Always there for [`CardId::Own`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,

    /// `None` also when the plugin could not reach it as it gave the card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster: Option<Poster>,

    pub shape: CardShape,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,

    /// What opening the card plays at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<CardPlay>,

    /// Where the card comes from. Its `play` and the link of its poster are good for no other installation. It is not
    /// in the JSON: an installation that ends leaves nothing on the disk that goes by it.
    #[serde(skip)]
    pub origin: Origin,
}

/// What a card stands for.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardId {
    /// Whatever else the plugin said about the card.
    Tmdb { kind: TitleKind, id: u32 },

    /// Means something only to the plugin the card is from.
    Own(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleKind {
    Movie,
    Tv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardShape {
    #[default]
    Poster,
    Wide,
    Square,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardPlay {
    /// Id of a source of the same plugin.
    pub source: String,

    pub file: SourceFile,
}

/// What the cards of a plugin may refer to.
pub(crate) struct CardRules<'plugin, F> {
    /// Of the answer they are in.
    pub(crate) origin: Origin,

    pub(crate) sources: &'plugin [Source],

    /// Whether a poster may be loaded from an address. A card without its poster is still good.
    pub(crate) can_show: F,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CardAnswer {
    id: Field<String>,
    title: Field<String>,
    poster: Field<String>,
    shape: Field<CardShape>,
    note: Field<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TmdbAnswer {
    kind: Field<TitleKind>,
    id: Field<NonZeroU32>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PlayAnswer {
    source: Field<String>,
}

impl Card {
    /// What stays of the card without the plugin: nothing that only the plugin could use, and of its poster nothing
    /// that may be a token.
    pub(crate) fn outliving(&self) -> Self {
        Self { poster: self.poster.as_ref().map(Poster::outliving), play: None, ..self.clone() }
    }

    /// What of the card goes into the database: a file that is too long for it stays out with the whole `play`.
    pub(crate) fn kept(&self) -> Cow<'_, Self> {
        let file = self.play.as_ref().map(|play| play.file.answer.to_string());
        let is_file_long = file.is_some_and(|file| file.len() > MAX_KEPT_FILE_BYTES);

        if is_file_long { Cow::Owned(Self { play: None, ..self.clone() }) } else { Cow::Borrowed(self) }
    }
}

impl fmt::Debug for Card {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The title says what the user watches. The link, the file and even the id may hold a token.
        formatter.debug_struct("Card").field("id", &self.id).field("shape", &self.shape).finish_non_exhaustive()
    }
}

impl fmt::Debug for CardId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Many sites know their films only by an address.
        formatter.write_str(match self {
            Self::Tmdb { .. } => "Tmdb(..)",
            Self::Own(_) => "Own(..)",
        })
    }
}

impl<F: Fn(&Url) -> bool> CardRules<'_, F> {
    fn poster(&self, poster: Field<String>) -> Result<Option<Poster>, Mistake> {
        let Some(poster) = poster.text("poster", MAX_ADDRESS_CHARS)? else { return Ok(None) };

        let url = read_address("poster", &poster)?;
        Ok((self.can_show)(&url).then(|| Poster::from(url)))
    }

    /// The source may be left out when there is only one.
    fn source(&self, source: Field<String>) -> Result<String, Mistake> {
        match (source.optional("source")?, self.sources) {
            (Some(id), sources) if sources.iter().any(|known| known.id == id) => Ok(id),
            (Some(_), _) => Err(Mistake::UnknownSource),
            (None, [only]) => Ok(only.id.clone()),
            (None, _) => Err(Mistake::Missing("source")),
        }
    }

    fn play(&self, mut answer: Value) -> Result<CardPlay, Mistake> {
        let file = take(&mut answer, "file");
        let fields: PlayAnswer = read_object(&answer)?;
        let source = self.source(fields.source)?;
        let file = file.ok_or(Mistake::Missing("file"))?;
        let file = read_file(file).map_err(|mistake| mistake.in_field("file"))?;

        Ok(CardPlay { source, file })
    }
}

fn read_tmdb(answer: &Value) -> Result<CardId, Mistake> {
    let fields: TmdbAnswer = read_object(answer)?;

    Ok(CardId::Tmdb { kind: fields.kind.required("kind")?, id: fields.id.required("id")?.get() })
}

fn read_id(id: Field<String>, tmdb: Option<&Value>) -> Result<CardId, Mistake> {
    let Some(tmdb) = tmdb else { return id.short_id(MAX_ID_CHARS).map(CardId::Own) };

    // Nothing needs it here, but a wrong value is a mistake all the same.
    id.optional("id")?;

    read_tmdb(tmdb).map_err(|mistake| mistake.in_field("tmdb"))
}

pub(super) fn read_card(mut answer: Value, rules: &CardRules<'_, impl Fn(&Url) -> bool>) -> Result<Card, Mistake> {
    let tmdb = take(&mut answer, "tmdb");
    let play = take(&mut answer, "play");
    let fields: CardAnswer = read_object(&answer)?;
    let id = read_id(fields.id, tmdb.as_ref())?;
    let title = fields.title.text("title", MAX_TEXT_CHARS)?;

    // Nobody but the plugin could tell what the card is.
    if title.is_none() && matches!(id, CardId::Own(_)) {
        return Err(Mistake::Missing("title"));
    }

    let play = play.map(|play| rules.play(play).map_err(|mistake| mistake.in_field("play")));

    Ok(Card {
        id,
        title,
        poster: rules.poster(fields.poster)?,
        shape: fields.shape.optional("shape")?.unwrap_or_default(),
        note: fields.note.text("note", MAX_TEXT_CHARS)?,
        play: play.transpose()?,
        origin: rules.origin,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::manifest::Text;

    const POSTER: &str = "https://cdn.example.com/news.jpg";

    fn source(id: &str) -> Source {
        let title = Text::Same("HD".to_owned());

        Source { id: id.to_owned(), title, has_releases: true, has_screen: false, has_progress: false }
    }

    fn read_from(sources: &[Source], answer: &Value) -> Result<Card, String> {
        let can_show = |url: &Url| url.host_str() == Some("cdn.example.com");
        let rules = CardRules { origin: Origin::default(), sources, can_show };

        read_card(answer.clone(), &rules).map_err(|mistake| mistake.to_string())
    }

    fn read(answer: &Value) -> Result<Card, String> {
        read_from(&[source("hd")], answer)
    }

    /// The smallest card of a plugin itself with one more field, or another value of one it has.
    fn news_with(field: &str, value: Value) -> Value {
        let mut answer = json!({ "id": "news", "title": "News" });
        answer[field] = value;

        answer
    }

    fn refusal(answer: &Value) -> String {
        read(answer).unwrap_err()
    }

    fn news() -> Card {
        Card {
            id: CardId::Own("news".to_owned()),
            title: Some("News".to_owned()),
            poster: None,
            shape: CardShape::Poster,
            note: None,
            play: None,
            origin: Origin::default(),
        }
    }

    fn file() -> Value {
        json!({ "id": "news/live", "title": "Live", "token": "abc" })
    }

    #[test]
    fn an_id_and_a_title_are_enough() {
        let card = read(&json!({ "id": "news", "title": "News" }));

        assert_eq!(card, Ok(news()));
    }

    #[test]
    fn a_full_card_is_read() {
        let answer = json!({
            "id": "news", "title": "News", "poster": POSTER, "shape": "wide", "note": "Live",
            "play": { "source": "hd", "file": file() }, "fromNewerApi": 1,
        });

        let card = read(&answer);

        let play = CardPlay { source: "hd".to_owned(), file: read_file(file()).unwrap() };
        let (poster, note) = (Poster::parse(POSTER), Some("Live".to_owned()));
        assert_eq!(card, Ok(Card { poster, shape: CardShape::Wide, note, play: Some(play), ..news() }));
    }

    #[test]
    fn a_card_with_tmdb_is_the_title_of_tmdb() {
        let card = read(&json!({ "id": "news", "tmdb": { "kind": "tv", "id": 1_399 } }));

        assert_eq!(card, Ok(Card { id: CardId::Tmdb { kind: TitleKind::Tv, id: 1_399 }, title: None, ..news() }));
    }

    #[test]
    fn null_and_blank_texts_are_the_same_as_none() {
        let blank = read(&json!({ "id": "news", "title": "News", "poster": "", "note": " " }));
        let null = read(&json!({ "id": "news", "title": "News", "poster": null, "tmdb": null, "play": null }));

        assert_eq!(blank, Ok(news()));
        assert_eq!(null, Ok(news()));
    }

    #[test]
    fn what_is_no_object_is_refused() {
        assert_eq!(refusal(&json!(["news", "News"])), "it is not an object");
    }

    #[test]
    fn a_card_that_stands_for_nothing_is_refused() {
        assert_eq!(refusal(&json!({ "title": "News" })), "`id` is missing");
        assert_eq!(refusal(&news_with("id", json!(" "))), "`id` is empty");
    }

    #[test]
    fn an_own_card_without_a_title_is_refused() {
        assert_eq!(refusal(&json!({ "id": "news" })), "`title` is missing");
        assert_eq!(refusal(&news_with("title", json!(""))), "`title` is missing");
    }

    #[test]
    fn a_wrong_tmdb_is_refused_even_with_an_own_id() {
        for (tmdb, expected) in [
            (json!(603), "`tmdb`: it is not an object"),
            (json!({ "id": 603 }), "`tmdb`: `kind` is missing"),
            (json!({ "kind": "person", "id": 603 }), "`tmdb`: `kind` has a wrong value"),
            (json!({ "kind": "movie", "id": 0 }), "`tmdb`: `id` has a wrong value"),
        ] {
            assert_eq!(refusal(&news_with("tmdb", tmdb)), expected);
        }
    }

    #[test]
    fn a_wrong_id_is_refused_even_with_tmdb() {
        let refused = refusal(&json!({ "id": 603, "tmdb": { "kind": "movie", "id": 603 } }));

        assert_eq!(refused, "`id` has a wrong value");
    }

    #[test]
    fn an_unknown_shape_is_refused() {
        assert_eq!(refusal(&news_with("shape", json!("round"))), "`shape` has a wrong value");
    }

    #[test]
    fn the_longest_text_allowed_is_read() {
        let title = "я".repeat(MAX_TEXT_CHARS);

        let card = read(&news_with("title", json!(title)));

        assert_eq!(card, Ok(Card { title: Some(title), ..news() }));
    }

    #[test]
    fn texts_that_are_too_long_are_refused() {
        let texts = [("title", MAX_TEXT_CHARS), ("note", MAX_TEXT_CHARS)];
        let others = [("id", MAX_ID_CHARS), ("poster", MAX_ADDRESS_CHARS)];

        for (field, limit) in texts.into_iter().chain(others) {
            let refused = refusal(&news_with(field, json!("a".repeat(limit + 1))));

            assert_eq!(refused, format!("`{field}` is longer than {limit} characters"));
        }
    }

    #[test]
    fn a_poster_out_of_reach_is_dropped_and_the_card_stays() {
        let card = read(&news_with("poster", json!("http://192.168.0.1/news.jpg")));

        assert_eq!(card, Ok(news()));
    }

    #[test]
    fn the_checked_address_is_the_one_that_is_shown() {
        let card = read(&news_with("poster", json!("https:\\\\cdn.example.com\\news\n.jpg"))).unwrap();

        assert_eq!(card.poster.unwrap().link(), Some(POSTER));
    }

    #[test]
    fn a_poster_that_is_no_address_is_refused() {
        for poster in ["news.jpg", "file:///etc/passwd"] {
            let refused = refusal(&news_with("poster", json!(poster)));

            assert_eq!(refused, "`poster` is not an http or https address");
        }
    }

    #[test]
    fn the_only_source_need_not_be_named() {
        let card = read(&news_with("play", json!({ "file": file() }))).unwrap();

        assert_eq!(card.play.unwrap().source, "hd");
    }

    #[test]
    fn one_of_several_sources_has_to_be_named() {
        let sources = [source("hd"), source("sd")];

        let refused = read_from(&sources, &news_with("play", json!({ "file": file() }))).unwrap_err();

        assert_eq!(refused, "`play`: `source` is missing");
    }

    #[test]
    fn a_wrong_play_is_refused() {
        for (play, expected) in [
            (json!("news/live"), "`play`: it is not an object"),
            (json!({ "source": "sd", "file": file() }), "`play`: `source` is not one of the plugin's sources"),
            (json!({}), "`play`: `file` is missing"),
            (json!({ "file": { "id": "news/live" } }), "`play`: `file`: `title` is missing"),
        ] {
            assert_eq!(refusal(&news_with("play", play)), expected);
        }
    }

    #[test]
    fn json_for_the_database_holds_the_whole_card() {
        let own = json!({ "id": "news", "title": "News", "poster": POSTER, "play": { "file": file() } });
        let film = json!({ "tmdb": { "kind": "movie", "id": 603 }, "shape": "square", "note": "4K" });

        for answer in [own, film] {
            let card = read(&answer).unwrap();

            let json = serde_json::to_string(&card).unwrap();

            assert_eq!(serde_json::from_str::<Card>(&json).unwrap(), card);
        }
    }

    #[test]
    fn json_for_the_database_stays_readable_for_other_versions() {
        let own = read(&news_with("play", json!({ "file": file() }))).unwrap();
        let film = read(&json!({ "tmdb": { "kind": "movie", "id": 603 }, "poster": POSTER })).unwrap();

        let written = json!([own, film, film.outliving()]);

        let play = json!({ "source": "hd", "file": file() });
        let id = json!({ "tmdb": { "kind": "movie", "id": 603 } });
        let hash = film.poster.unwrap().hash();
        let expected = json!([
            { "id": { "own": "news" }, "title": "News", "shape": "poster", "play": play },
            { "id": id, "poster": { "link": POSTER }, "shape": "poster" },
            { "id": id, "poster": { "kept": hash.as_str() }, "shape": "poster" },
        ]);
        assert_eq!(written, expected);
    }

    /// A card whose file has `size_bytes` of JSON.
    fn playing(size_bytes: usize) -> Card {
        let empty = json!({ "id": "1", "title": "Live", "token": "" });
        let token = "a".repeat(size_bytes - empty.to_string().len());

        read(&news_with("play", json!({ "file": { "id": "1", "title": "Live", "token": token } }))).unwrap()
    }

    #[test]
    fn the_longest_file_allowed_is_kept() {
        let card = playing(MAX_KEPT_FILE_BYTES);

        assert_eq!(*card.kept(), card);
    }

    #[test]
    fn a_longer_file_is_not_kept_but_its_card_is() {
        let card = playing(MAX_KEPT_FILE_BYTES + 1);

        assert_eq!(*card.kept(), news());
    }

    #[test]
    fn logs_do_not_show_what_the_card_is() {
        let address = "https://films.example.com/watch?id=7&token=hunter2";
        let answer = json!({ "id": address, "title": "News", "poster": POSTER, "play": { "file": file() } });
        let film = json!({ "tmdb": { "kind": "movie", "id": 603 } });

        let shown = [answer, film].map(|answer| format!("{:?}", read(&answer).unwrap()));

        assert_eq!(shown, ["Card { id: Own(..), shape: Poster, .. }", "Card { id: Tmdb(..), shape: Poster, .. }"]);
    }
}
