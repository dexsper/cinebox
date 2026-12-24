//! What a source has of a title: releases and the files in them.

use std::fmt;

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::answer::{Field, Mistake, read_list, read_object, refuse_repeated};
use crate::runtime::CallError;

const MAX_RELEASES: usize = 500;
const MAX_FILES: usize = 5_000;

/// One voice-over, quality or server.
#[derive(Clone, PartialEq)]
pub struct Release {
    pub id: String,

    pub title: String,

    pub voice: Option<String>,

    pub quality: Option<String>,

    /// The whole object of the plugin, given back to it untouched.
    pub(crate) answer: Value,
}

/// A film or one episode.
#[derive(Clone, PartialEq)]
pub struct SourceFile {
    /// Stays the same from one answer to the next.
    pub id: String,

    pub title: String,

    pub season: Option<u32>,

    pub episode: Option<u32>,

    /// The whole object of the plugin, given back to it untouched.
    pub(crate) answer: Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ReleaseAnswer {
    id: Field<String>,
    title: Field<String>,
    voice: Field<String>,
    quality: Field<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct FileAnswer {
    id: Field<String>,
    title: Field<String>,
    season: Field<u32>,
    episode: Field<u32>,
}

impl fmt::Debug for Release {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The title may say what the user watches, and the answer of a plugin, the id too, may hold a token.
        let mut shown = formatter.debug_struct("Release");
        shown.field("voice", &self.voice).field("quality", &self.quality).finish_non_exhaustive()
    }
}

impl fmt::Debug for SourceFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As in `Release`.
        let mut shown = formatter.debug_struct("SourceFile");
        shown.field("season", &self.season).field("episode", &self.episode).finish_non_exhaustive()
    }
}

/// Writes what the plugin gave: the other fields are read out of it again.
impl Serialize for SourceFile {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.answer.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SourceFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read_file(Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

fn read_release(answer: Value) -> Result<Release, Mistake> {
    let fields: ReleaseAnswer = read_object(&answer)?;

    Ok(Release {
        id: fields.id.id()?,
        title: fields.title.required("title")?,
        voice: fields.voice.optional("voice")?,
        quality: fields.quality.optional("quality")?,
        answer,
    })
}

fn read_release_list(answer: Value) -> Result<Vec<Release>, Mistake> {
    let releases = read_list(answer, MAX_RELEASES, read_release)?;
    refuse_repeated(releases.iter().map(|release| release.id.as_str()))?;

    Ok(releases)
}

pub(crate) fn read_releases(answer: Value) -> Result<Vec<Release>, CallError> {
    read_release_list(answer).map_err(|mistake| mistake.into_error("list of releases"))
}

pub(crate) fn read_file(answer: Value) -> Result<SourceFile, Mistake> {
    let fields: FileAnswer = read_object(&answer)?;

    Ok(SourceFile {
        id: fields.id.id()?,
        title: fields.title.required("title")?,
        season: fields.season.optional("season")?,
        episode: fields.episode.optional("episode")?,
        answer,
    })
}

fn read_file_list(answer: Value) -> Result<Vec<SourceFile>, Mistake> {
    let files = read_list(answer, MAX_FILES, read_file)?;
    refuse_repeated(files.iter().map(|file| file.id.as_str()))?;

    Ok(files)
}

pub(crate) fn read_files(answer: Value) -> Result<Vec<SourceFile>, CallError> {
    read_file_list(answer).map_err(|mistake| mistake.into_error("list of files"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn numbered(index: usize) -> Value {
        json!({ "id": index.to_string(), "title": "HD" })
    }

    #[test]
    fn a_release_keeps_the_whole_answer() {
        let answer = json!({ "id": "hd", "title": "HD", "voice": "Dub", "quality": "1080p", "page": 7 });

        let releases = read_releases(json!([answer])).unwrap();

        let expected = Release {
            id: "hd".to_owned(),
            title: "HD".to_owned(),
            voice: Some("Dub".to_owned()),
            quality: Some("1080p".to_owned()),
            answer,
        };
        assert_eq!(releases, [expected]);
    }

    #[test]
    fn a_file_keeps_the_whole_answer() {
        let answer = json!({ "id": "s1e2", "title": "Two", "season": 1, "episode": 2, "page": 7 });

        let files = read_files(json!([answer])).unwrap();

        let title = "Two".to_owned();
        let expected = SourceFile { id: "s1e2".to_owned(), title, season: Some(1), episode: Some(2), answer };
        assert_eq!(files, [expected]);
    }

    #[test]
    fn null_is_the_same_as_a_missing_field() {
        let files = read_files(json!([{ "id": "film", "title": "Film", "season": null }])).unwrap();

        assert_eq!(files[0].season, None);
        assert_eq!(files[0].episode, None);
    }

    #[test]
    fn a_source_may_have_no_releases() {
        let releases = read_releases(json!([]));

        assert_eq!(releases, Ok(Vec::new()));
    }

    #[test]
    fn a_release_may_have_no_files() {
        let files = read_files(json!([]));

        assert_eq!(files, Ok(Vec::new()));
    }

    #[test]
    fn an_answer_that_is_no_list_is_refused() {
        let error = read_releases(Value::Null).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of releases: it is not a list");
    }

    #[test]
    fn a_list_in_place_of_a_file_is_refused() {
        let error = read_files(json!([["film", "Film"]])).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of files: entry 0: it is not an object");
    }

    #[test]
    fn a_release_without_a_title_is_refused() {
        let error = read_releases(json!([{ "id": "hd" }])).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of releases: entry 0: `title` is missing");
    }

    #[test]
    fn an_empty_id_is_refused() {
        let error = read_files(json!([numbered(0), { "id": " ", "title": "Film" }])).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of files: entry 1: `id` is empty");
    }

    #[test]
    fn an_id_used_twice_is_refused() {
        let error = read_releases(json!([numbered(0), numbered(1), numbered(0)])).unwrap_err();

        let expected = "the plugin gave a wrong list of releases: entry 2: another entry has the same `id`";
        assert_eq!(error.to_string(), expected);
    }

    #[test]
    fn an_error_names_the_field_and_not_its_value() {
        let error = read_files(json!([{ "id": "film", "title": "Film", "season": "token" }])).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of files: entry 0: `season` has a wrong value");
    }

    #[test]
    fn the_most_releases_allowed_are_read() {
        let most: Vec<Value> = (0..MAX_RELEASES).map(numbered).collect();

        let releases = read_releases(Value::Array(most)).unwrap();

        assert_eq!(releases.len(), MAX_RELEASES);
    }

    #[test]
    fn too_many_releases_are_refused() {
        let too_many: Vec<Value> = (0..=MAX_RELEASES).map(numbered).collect();

        let error = read_releases(Value::Array(too_many)).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of releases: it has more than 500 entries");
    }

    #[test]
    fn the_most_files_allowed_are_read() {
        let most: Vec<Value> = (0..MAX_FILES).map(numbered).collect();

        let files = read_files(Value::Array(most)).unwrap();

        assert_eq!(files.len(), MAX_FILES);
    }

    #[test]
    fn too_many_files_are_refused() {
        let too_many: Vec<Value> = (0..=MAX_FILES).map(numbered).collect();

        let error = read_files(Value::Array(too_many)).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong list of files: it has more than 5000 entries");
    }
}
