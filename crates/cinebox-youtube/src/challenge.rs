//! The `n` and `sig` challenges of a media url, and the url once the player has answered them.

use reqwest::Url;

use crate::error::Error;
use crate::formats::MediaUrl;
use crate::jsc::Challenge;

const N_PARAM: &str = "n";
/// `sp` of a `signatureCipher` when it names no parameter.
const DEFAULT_SIG_PARAM: &str = "signature";

/// A media url with the challenges still in it.
#[derive(Debug)]
pub(crate) struct LockedUrl {
    url: Url,
    n: Option<String>,
    sig: Option<Sig>,
}

#[derive(Debug)]
struct Sig {
    param: String,
    value: String,
}

impl LockedUrl {
    /// `Error::BadCipher` when the url does not parse or a `signatureCipher` lacks `url` or `s`.
    pub(crate) fn parse(media: MediaUrl<'_>) -> Result<Self, Error> {
        let (url, sig) = match media {
            MediaUrl::Plain(url) => (url.to_owned(), None),
            MediaUrl::Ciphered(cipher) => split_cipher(cipher).map(|(url, sig)| (url, Some(sig)))?,
        };
        let url = Url::parse(&url).map_err(|_| Error::BadCipher)?;
        let n = url.query_pairs().find(|(name, _)| name == N_PARAM).map(|(_, value)| value.into_owned());

        Ok(Self { url, n, sig })
    }

    /// The challenges to solve, `sig` before `n`; [`LockedUrl::unlock`] takes the answers in this order.
    #[must_use]
    pub(crate) fn challenges(&self) -> Vec<(Challenge, String)> {
        let sig = self.sig.as_ref().map(|sig| (Challenge::Sig, sig.value.clone()));
        let n = self.n.as_ref().map(|n| (Challenge::N, n.clone()));

        sig.into_iter().chain(n).collect()
    }

    /// The playable url, built with the next answers from `answers`; `Error::BadCipher` when they run out first.
    pub(crate) fn unlock(self, answers: &mut impl Iterator<Item = String>) -> Result<String, Error> {
        let Self { mut url, n, sig } = self;
        let mut next_answer = || answers.next().ok_or(Error::BadCipher);
        let sig = sig.map(|sig| next_answer().map(|value| (sig.param, value))).transpose()?;
        let n = n.map(|_| next_answer()).transpose()?;

        rewrite_query(&mut url, n.as_deref(), sig.as_ref());

        Ok(url.into())
    }
}

/// Swap the `n` value for `n` and append the signature as its own parameter.
fn rewrite_query(url: &mut Url, n: Option<&str>, sig: Option<&(String, String)>) {
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let mut query = url.query_pairs_mut();

    query.clear();

    for (name, value) in &pairs {
        let value = if name == N_PARAM { n.unwrap_or(value) } else { value };

        query.append_pair(name, value);
    }

    if let Some((param, value)) = sig {
        query.append_pair(param, value);
    }
}

/// `url`, `s` and `sp` of a `signatureCipher` query.
fn split_cipher(cipher: &str) -> Result<(String, Sig), Error> {
    let mut url = None;
    let mut value = None;
    let mut param = None;

    for (name, field) in url::form_urlencoded::parse(cipher.as_bytes()) {
        match name.as_ref() {
            "url" => url = Some(field.into_owned()),
            "s" => value = Some(field.into_owned()),
            "sp" => param = Some(field.into_owned()),
            _ => {}
        }
    }

    let (Some(url), Some(value)) = (url, value) else { return Err(Error::BadCipher) };
    let param = param.unwrap_or_else(|| DEFAULT_SIG_PARAM.to_owned());

    Ok((url, Sig { param, value }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked(media: MediaUrl<'_>) -> LockedUrl {
        LockedUrl::parse(media).unwrap()
    }

    #[test]
    fn plain_url_swaps_n() {
        let locked = locked(MediaUrl::Plain("https://r1.googlevideo.com/videoplayback?a=1&n=abc&b=2"));

        assert_eq!(locked.challenges(), [(Challenge::N, "abc".to_owned())]);

        let url = locked.unlock(&mut ["xyz".to_owned()].into_iter()).unwrap();

        assert_eq!(url, "https://r1.googlevideo.com/videoplayback?a=1&n=xyz&b=2");
    }

    #[test]
    fn cipher_appends_the_signature() {
        let cipher = "s=SIG%3D%3D&sp=sig&url=https%3A%2F%2Fr1.googlevideo.com%2Fvideoplayback%3Fn%3Dabc";
        let locked = locked(MediaUrl::Ciphered(cipher));

        assert_eq!(locked.challenges(), [(Challenge::Sig, "SIG==".to_owned()), (Challenge::N, "abc".to_owned())]);

        let answers = ["GIS==".to_owned(), "xyz".to_owned()];
        let url = locked.unlock(&mut answers.into_iter()).unwrap();

        assert_eq!(url, "https://r1.googlevideo.com/videoplayback?n=xyz&sig=GIS%3D%3D");
    }

    #[test]
    fn cipher_without_s_is_rejected() {
        let result = LockedUrl::parse(MediaUrl::Ciphered("url=https%3A%2F%2Fexample.com%2F"));

        assert!(matches!(result, Err(Error::BadCipher)), "{result:?}");
    }

    #[test]
    fn missing_answer_is_an_error() {
        let locked = locked(MediaUrl::Plain("https://example.com/v?n=abc"));

        let result = locked.unlock(&mut std::iter::empty());

        assert!(matches!(result, Err(Error::BadCipher)), "{result:?}");
    }
}
