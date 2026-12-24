//! The sections of plugins: their cards and the filters they compute.

use std::cell::RefCell;

use serde_json::{Value, json};
use url::Url;

use super::records::Record;
use super::{Answer, Registry};
use crate::host::web::Access;
use crate::manifest::{Filter, PluginId};
use crate::runtime::{Call, CallError, StopReason, Target};
use crate::section::{CardRules, SectionId, SectionPage, SectionRequest, read_filters, read_page};

/// Enough for the author of a plugin to see what is missing. A site may give every picture a host of its own.
const MAX_TOLD_HOSTS: usize = 3;

/// The posters of one page that the plugin may not show.
#[derive(Default)]
struct RefusedPosters {
    count: usize,

    /// The first ones, without repeats.
    hosts: Vec<String>,
}

impl RefusedPosters {
    fn add(&mut self, url: &Url) {
        self.count += 1;
        let host = url.host_str().unwrap_or_default();

        if self.hosts.len() < MAX_TOLD_HOSTS && !self.hosts.iter().any(|told| told == host) {
            self.hosts.push(host.to_owned());
        }
    }

    /// One line for the whole page, however many there are.
    fn log(&self, plugin: &PluginId) {
        if self.count == 0 {
            return;
        }

        let (count, hosts) = (self.count, self.hosts.join(", "));
        tracing::warn!(%plugin, count, hosts, "cards are shown without posters of sites that are not in `hosts`");
    }
}

impl Registry {
    /// Cards come without the posters the plugin may not reach.
    pub async fn load_section(&self, section: &SectionId, request: &SectionRequest) -> Result<SectionPage, CallError> {
        let plugin = &section.plugin;
        let target = Target::Load { section: section.section.clone() };
        let call = Call::new(target).option("page", request.page).option("filter", json!(request.filter));
        let Answer { value, edition } = self.answer(plugin, &call).await?;
        let record = self.inner.ledger.get(plugin).ok_or(CallError::Unavailable)?;

        // The update came right after the answer, and the sources and the hosts of the new code are others.
        if record.edition() != edition {
            return Err(CallError::Stopped(StopReason::Closed));
        }

        let access = record.current.configuration(self.inner.language()).access;

        self.noted(plugin, read_cards(value, &record, &access))
    }

    /// Only for a section with [`crate::Filters::Computed`]: others have theirs in the manifest.
    pub async fn section_filters(&self, section: &SectionId) -> Result<Vec<Filter>, CallError> {
        let target = Target::Filters { section: section.section.clone() };
        let answer = self.call(&section.plugin, &Call::new(target)).await?;

        self.noted(&section.plugin, read_filters(&answer))
    }
}

/// `record` is of the plugin that gave the answer.
fn read_cards(answer: Value, record: &Record, access: &Access) -> Result<SectionPage, CallError> {
    let manifest = &record.current.manifest;
    let refused = RefCell::new(RefusedPosters::default());

    let can_show = |url: &Url| {
        let is_in_reach = access.reach_picture(url).is_ok();

        if !is_in_reach {
            refused.borrow_mut().add(url);
        }

        is_in_reach
    };

    let page = read_page(answer, &CardRules { origin: record.origin, sources: &manifest.sources, can_show });
    refused.into_inner().log(&manifest.id);

    page
}
