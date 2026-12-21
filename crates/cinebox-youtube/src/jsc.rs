//! `n` and `sig` challenges solved by the player's own JavaScript in `QuickJS`.

mod engine;
mod preprocess;
mod worker;

pub(crate) use engine::Challenge;
pub(crate) use worker::JsWorker;

/// Player JavaScript failures.
#[derive(Debug, Clone, thiserror::Error)]
pub enum JsError {
    #[error("player javascript does not parse")]
    Parse,

    #[error("player javascript has an unexpected layout")]
    Layout,

    #[error("player javascript has no signature timestamp")]
    NoTimestamp,

    #[error("script threw: {0}")]
    Eval(String),

    #[error("player javascript is not loaded")]
    NotLoaded,

    #[error("the youtube javascript thread is gone")]
    WorkerGone,
}

/// Disk storage for preprocessed players.
///
/// Called on the JS thread, so a method may block on I/O. A failure to save is the implementor's to log; `load`
/// returns `None` for a missing or unreadable entry, and the player is then downloaded again.
pub trait PlayerCache: Send + Sync {
    /// `key` names one player and one preprocessing version; it is ASCII letters, digits, `-` and `_`.
    fn load(&self, key: &str) -> Option<CachedPlayer>;

    /// Store `player` under `key`. Entries under other keys are stale and may be dropped.
    fn save(&self, key: &str, player: &CachedPlayer);
}

/// A preprocessed player as [`PlayerCache`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedPlayer {
    /// `signatureTimestamp` the player request must carry.
    pub signature_timestamp: u32,
    /// JavaScript that fills `_result.n` and `_result.sig` when run as the body of `function (_result)`.
    pub code: String,
}

/// Id of a player build, such as `32ecd6ef` in `/s/player/32ecd6ef/...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlayerId(String);

impl PlayerId {
    const MAX_LEN: usize = 16;

    /// `None` unless `id` is 1 to 16 ASCII letters, digits, `-` or `_`, so that it is safe in a path or a key.
    pub(crate) fn parse(id: &str) -> Option<Self> {
        let is_id_char = |letter: char| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_';
        let is_valid = !id.is_empty() && id.len() <= Self::MAX_LEN && id.chars().all(is_id_char);

        is_valid.then(|| Self(id.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const N_INPUT: &str = "rYKKd90cGmViBQaX";
    const SIG_INPUT: &str = concat!(
        "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F202122232425262728292A2B2C2D2E2F",
        "303132333435363738393A3B3C3D3E3F404142434445464748494A4B4C4D4E4F505152535455565758595A5B5C5D5E5F",
        "606162636465666768696A",
    );

    /// Answers of yt-dlp EJS (commit 5af8de3) run in bun on the same players: file name, `n`, `sig`.
    const EJS_CASES: &[(&str, &str, &str)] = &[
        (
            "28c28ac0-tcl.js",
            "v3AtBn99yZFtq",
            concat!(
                "2A66656463626160675E5D695B5A595857565554535251504F4E4D4C4B4A493E47464544434241403F6A3D3C3B3A39",
                "3837363534333231302F2E2D2C2B5F292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D0C0B0A",
                "09080706050403",
            ),
        ),
        (
            "28c28ac0-tv.js",
            "Lh0g5nDTae8J_d6",
            concat!(
                "6867666564636261605F5E5D5C5B5A595857565554535251504F4E4D4C4B4A494847464544434241403F3E3D3C3B3A",
                "393837360034333231302F2E2D2C2B2A292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D0C0B",
                "0A09080706050403020135",
            ),
        ),
        (
            "32ecd6ef-tv.js",
            "fRNbHgHQWk_u38",
            concat!(
                "6A696867666564636261605F5E5D5C5B5A595857565554535251504F4E4D4C4B4A494847464544434241403F3E3D3C",
                "3B3A393837363534333231302F2E2D2C2B2A292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D",
                "0C0B0A09080306050007",
            ),
        ),
        (
            "3661b2b3-main.js",
            "tgcTVQWa8TJ",
            concat!(
                "696867666564636261605F5E5D5C5B5A595857565554535251504F4E4D4C4B4A494847464544434241403F3E3D023B",
                "3A393837363534333231302F2E2D2C2B2A292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D0C",
                "0B0A0908070605",
            ),
        ),
        (
            "3661b2b3-tcl.js",
            "40yTxc5suauj",
            concat!(
                "2E0102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F202122232425262728292A2B2C2D00",
                "2F3031326A3435363738393A3B3C3D3E3F694142434445464748494A4B4C4D4E4F505152535455565758595A5B5C5D",
                "5E5F6061626364656667",
            ),
        ),
        (
            "3661b2b3-tv.js",
            "tgcTVQWa8TJ",
            concat!(
                "696867666564636261605F5E5D5C5B5A595857565554535251504F4E4D4C4B4A494847464544434241403F3E3D023B",
                "3A393837363534333231302F2E2D2C2B2A292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D0C",
                "0B0A0908070605",
            ),
        ),
        (
            "92eef845-tv.js",
            "3tU2ya-IJqhNt",
            concat!(
                "5D6564636261605F5E445C5B5A595857565554535251504F4E4D4C4B4A494847464566434241403F3E3D3C3B3A3938",
                "37363500333231302F692D2C2B2A292827262524232221201F1E1D1C1B1A191817161514131211100F0E0D0C0B0A09",
                "080706050403020134",
            ),
        ),
        (
            "a8a2a618-tcl.js",
            "mMejX6WFp0tA0",
            concat!(
                "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F202122232425262728292A2B2C2D2E",
                "2F303132333435363738393A3B3C3D3E3F6A4142434445464748494A4B4C4D4E4F505152535455565758595A5B5C5D",
                "5E5F60616263646566676869",
            ),
        ),
        (
            "b485e332-tcl.js",
            "vSwisZogGk3ro4",
            concat!(
                "230E0405060703090A0B0C0D020F101112131415161718191A1B1C1D1E1F202122082425262728292A2B2C2D2E2F30",
                "3132333435363738393A3B3C3D3E3F404142434445464748494A4B4C4D4E4F505152535455565758595A5B5C5D5E5F",
                "6061626364656667",
            ),
        ),
        (
            "b485e332-tv.js",
            "3zbfWwYE4asG8",
            concat!(
                "01020304050607081D0A0B0C0D0E0F101112131415161718191A1B1C3A1E1F202122232425262700292A2B2C2D2E2F",
                "30313233343536373839283B3C3D3E3F404142434445464748494A4B4C4D4E4F505152535455565758595A5B5C5D5E",
                "5F606162636465666768696A",
            ),
        ),
    ];

    /// `CINEBOX_PLAYERS_DIR=<dir> cargo test --release -p cinebox-youtube -- --ignored matches_ejs --nocapture`,
    /// with the players named `<id>-<variant>.js` as in `EJS_CASES`. Runs on the JS thread, so it also checks
    /// that its stack is large enough.
    #[tokio::test]
    #[ignore = "needs the downloaded players in CINEBOX_PLAYERS_DIR"]
    async fn matches_ejs_answers() {
        let dir = std::env::var("CINEBOX_PLAYERS_DIR").unwrap_or_else(|_| panic!("CINEBOX_PLAYERS_DIR"));
        let worker = JsWorker::spawn(None);

        for (file, n_expected, sig_expected) in EJS_CASES {
            let path = std::path::Path::new(&dir).join(file);
            let player = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
            let id = PlayerId::parse(file.split('-').next().unwrap_or_default()).unwrap_or_else(|| panic!("{file}"));

            let answers = worker
                .run(move |players| {
                    let started = Instant::now();
                    let code = preprocess::preprocess(&player)?;
                    let preprocessed = started.elapsed();

                    players.load(&id, &player)?;

                    let loaded = started.elapsed();
                    let challenges = [(Challenge::N, N_INPUT.to_owned()), (Challenge::Sig, from_hex(SIG_INPUT))];
                    let answers = players.solve(&id, &challenges)?;
                    let solved = started.elapsed();

                    println!(
                        "preprocess {preprocessed:?} ({} bytes), preprocess and run {:?}, solve {:?}",
                        code.len(),
                        loaded.saturating_sub(preprocessed),
                        solved.saturating_sub(loaded)
                    );

                    Ok(answers)
                })
                .await
                .unwrap_or_else(|error| panic!("{file}: {error}"));

            assert_eq!(answers, [n_expected.to_string(), from_hex(sig_expected)], "{file}");
        }
    }

    /// EJS tests feed `sig` as bytes written in hex.
    fn from_hex(hex: &str) -> String {
        let pairs = hex.as_bytes().chunks(2);

        pairs.map(|pair| char::from(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())).collect()
    }
}
