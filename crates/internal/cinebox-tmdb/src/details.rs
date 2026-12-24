//! Movie/TV details and person combined credits (HTTP).

use cinebox_core::{CatalogItem, MediaDetails, MediaKind, PersonDetails, TmdbId};
use cinebox_net::NetConfig;

use crate::catalog_map::{CatalogListItem, catalog_items_from};
use crate::details_dto::{CollectionBody, MediaBody, PersonBody};
use crate::details_map::{MAX_ROW, media_from_body, person_from_body};
use crate::{Api, Error, send_json};

const DETAILS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);
const MEDIA_APPENDS: &str = "credits,videos,recommendations,similar,release_dates,content_ratings,\
                             alternative_titles,external_ids";

fn title_path(kind: MediaKind, id: TmdbId) -> Result<String, Error> {
    match kind {
        MediaKind::Movie => Ok(format!("movie/{}", id.get())),
        MediaKind::Tv => Ok(format!("tv/{}", id.get())),
        MediaKind::Person => Err(Error::UnsupportedKind),
    }
}

fn language_query(language: Option<&str>) -> Option<(&'static str, &str)> {
    let language = language.filter(|language| !language.is_empty())?;

    Some(("language", language))
}

pub(crate) async fn fetch_media(
    api: &Api,
    kind: MediaKind,
    id: TmdbId,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<MediaDetails, Error> {
    let url = api.url(&title_path(kind, id)?);
    let body: MediaBody = send_json(net, |client| {
        let request = api.get(client, &url).timeout(DETAILS_TIMEOUT);

        request.query(&[("append_to_response", MEDIA_APPENDS)]).query(language_query(language).as_slice())
    })
    .await?;

    let (mut details, collection_id) = media_from_body(body, kind, language)?;
    if let Some(col_id) = collection_id {
        match fetch_collection(net, api, col_id, language).await {
            Ok(items) => details.collection = items,
            Err(error) => {
                tracing::warn!(%error, collection = col_id, "tmdb collection fetch failed");
            }
        }
    }

    Ok(details)
}

pub(crate) async fn fetch_catalog_item(
    api: &Api,
    kind: MediaKind,
    id: TmdbId,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<CatalogItem, Error> {
    let url = api.url(&title_path(kind, id)?);
    let body: CatalogListItem = send_json(net, |client| {
        let request = api.get(client, &url).timeout(DETAILS_TIMEOUT);

        request.query(language_query(language).as_slice())
    })
    .await?;

    catalog_items_from([body], Some(kind), 1).pop().ok_or(Error::IncompletePayload)
}

pub(crate) async fn fetch_person(
    api: &Api,
    id: TmdbId,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<PersonDetails, Error> {
    let url = api.url(&format!("person/{}", id.get()));
    let body: PersonBody = send_json(net, |client| {
        let request = api.get(client, &url).timeout(DETAILS_TIMEOUT);

        request.query(&[("append_to_response", "combined_credits")]).query(language_query(language).as_slice())
    })
    .await?;

    person_from_body(body)
}

async fn fetch_collection(
    net: &NetConfig,
    api: &Api,
    id: u32,
    language: Option<&str>,
) -> Result<Vec<CatalogItem>, Error> {
    let url = api.url(&format!("collection/{id}"));
    let body: CollectionBody = send_json(net, |client| {
        let request = api.get(client, &url).timeout(DETAILS_TIMEOUT);

        request.query(language_query(language).as_slice())
    })
    .await?;

    Ok(catalog_items_from(body.parts.unwrap_or_default(), Some(MediaKind::Movie), MAX_ROW))
}
