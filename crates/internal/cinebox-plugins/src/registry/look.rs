//! The first look at a plugin: what it is and what it asks for, before the user agrees to anything.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use semver::Version;
use url::Url;

use super::code::CodeHash;
use super::records::Records;
use super::settings::Settings;
use super::source::InstallSource;
use super::{Inner, Registry};
use crate::bundle::{BuildError, Bundle};
use crate::compile::{self, CompileError, SourceFile};
use crate::host::Host;
use crate::manifest::tree::Tree;
use crate::manifest::{HostPattern, Manifest, ManifestError, PluginId, Problem, schema, source};
use crate::package::{Package, PackageError};
use crate::runtime::{Permit, Runner, Start, StopReason};

/// Every change of one plugin writes the manifests of all of them to disk.
const MAX_DESCRIPTION_BYTES: usize = 256 * 1_024;

/// Why a plugin cannot be installed or updated from where it is.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LookError {
    #[error("this is not a link")]
    NotALink,

    #[error(transparent)]
    Build(#[from] BuildError),

    #[error(transparent)]
    DoesNotStart(StopReason),

    /// The link of an installed plugin leads to a plugin with this id now.
    #[error("the link leads to another plugin, {0}")]
    OtherPlugin(PluginId),
}

/// What installing a plugin would do to the one with the same id.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Relation {
    /// There is no plugin with this id.
    New,

    Update {
        from: Version,
    },

    Downgrade {
        from: Version,
    },

    /// The version that is installed already. Its code may differ all the same.
    SameVersion,

    /// The id is taken by a plugin from another place. Its storage, settings and secrets are erased in any case.
    OtherSource {
        from: InstallSource,
    },
}

/// A plugin the user is asked about. [`Registry::install`] installs exactly this code.
pub struct Candidate {
    pub(super) source: InstallSource,
    pub(super) manifest: Manifest,
    pub(super) relation: Relation,
    pub(super) code: Code,
    new_hosts: Vec<HostPattern>,
}

/// Built code with the id that is written in it.
pub(super) struct Code {
    pub(super) plugin: PluginId,
    pub(super) hash: CodeHash,
    pub(super) bundle: Arc<Bundle>,
}

impl LookError {
    /// Whether nothing was heard from the server, so asking it again soon makes sense.
    pub(super) fn is_unanswered(&self) -> bool {
        matches!(self, Self::Build(BuildError::Package(PackageError::Download(_) | PackageError::TimedOut)))
    }
}

impl Relation {
    pub(super) fn between(records: &Records, source: &InstallSource, manifest: &Manifest) -> Self {
        let Some(installed) = records.get(&manifest.id) else { return Self::New };

        if !installed.source.is_same_place(source) {
            return Self::OtherSource { from: installed.source.clone() };
        }

        let from = installed.current.manifest.version.clone();

        match installed.current.compare(manifest) {
            Ordering::Less => Self::Update { from },
            Ordering::Greater => Self::Downgrade { from },
            Ordering::Equal => Self::SameVersion,
        }
    }

    /// Whether the plugin may go on with the storage and the settings of the installed one.
    pub(super) fn can_keep_data(&self) -> bool {
        match self {
            Self::Update { .. } | Self::Downgrade { .. } | Self::SameVersion => true,
            Self::New | Self::OtherSource { .. } => false,
        }
    }
}

impl Candidate {
    fn new(records: &Records, source: InstallSource, manifest: Manifest, code: Code) -> Self {
        let relation = Relation::between(records, &source, &manifest);
        let installed = records.get(&manifest.id).filter(|_| relation.can_keep_data());
        let new_hosts = match installed {
            Some(installed) => installed.current.new_hosts(&manifest.hosts),
            None => manifest.hosts.clone(),
        };

        Self { source, manifest, relation, code, new_hosts }
    }

    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    #[must_use]
    pub fn source(&self) -> &InstallSource {
        &self.source
    }

    #[must_use]
    pub fn relation(&self) -> &Relation {
        &self.relation
    }

    /// Those of the manifest's hosts that the user has not agreed to for this plugin yet.
    #[must_use]
    pub fn new_hosts(&self) -> &[HostPattern] {
        &self.new_hosts
    }

    /// Whether only the id says that this is the installed plugin: both came from files, which do not name their
    /// author. The user has to be asked before [`Registry::install`] is told to keep the data, passwords included.
    #[must_use]
    pub fn has_unknown_author(&self) -> bool {
        self.relation.can_keep_data() && matches!(self.source, InstallSource::File(_))
    }
}

impl fmt::Debug for Candidate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut candidate = formatter.debug_struct("Candidate");
        candidate.field("plugin", &self.manifest.id).field("version", &self.manifest.version);
        candidate.field("source", &self.source).field("relation", &self.relation).finish_non_exhaustive()
    }
}

impl Code {
    pub(super) async fn build(package: Package) -> Result<Self, BuildError> {
        let (bundle, plugin) = Bundle::build(package.entry, &package.files).await?;

        Ok(Self { plugin, hash: CodeHash::of(&bundle), bundle: Arc::new(bundle) })
    }

    /// The manifest out of what the code gave to `definePlugin`.
    async fn read_manifest(&self, description: &str) -> Result<Manifest, BuildError> {
        if description.len() > MAX_DESCRIPTION_BYTES {
            return Err(ManifestError::TooBig.into());
        }

        let no_definition = |_| ManifestError::NoDefinition { file: self.bundle.entry().to_owned() };
        let tree: Tree = serde_json::from_str(description).map_err(no_definition)?;

        match schema::read(&tree, &self.plugin) {
            Ok(manifest) => {
                let warnings = self.located(manifest.warnings).await?;

                Ok(Manifest { warnings, ..manifest })
            }
            Err(problems) => Err(ManifestError::Problems(self.located(problems).await?).into()),
        }
    }

    async fn located(&self, mut problems: Vec<Problem>) -> Result<Vec<Problem>, CompileError> {
        let bundle = Arc::clone(&self.bundle);
        let located = compile::on_deep_stack(move || {
            source::locate(SourceFile { path: bundle.entry(), text: bundle.entry_source() }, &mut problems);

            // Only now: a place is found by the whole name.
            problems.into_iter().map(Problem::shortened).collect()
        });

        located.await
    }
}

impl Inner {
    pub(super) async fn download(&self, link: &Url) -> Result<Code, LookError> {
        let downloader = (self.downloader)(self.net());
        let package = Package::from_link(&downloader, link).await.map_err(BuildError::from)?;

        Ok(Code::build(package).await?)
    }

    /// The right to [`Self::describe`] some code.
    pub(super) async fn look_permit(&self) -> Result<Permit, LookError> {
        self.living.look_permit().await.map_err(LookError::DoesNotStart)
    }

    /// Run `code` once, without network and storage, to learn its manifest.
    pub(super) async fn describe(&self, code: &Code, permit: Permit) -> Result<Manifest, LookError> {
        let start = Start {
            bundle: Arc::clone(&code.bundle),
            host: Arc::new(Host::new(code.plugin.clone(), None)),
            config: Settings::default().to_json(self.language()),
            limits: self.limits,
        };

        let (runner, description) = Runner::start(start, permit).await.map_err(LookError::DoesNotStart)?;
        drop(runner);

        Ok(code.read_manifest(&description).await?)
    }
}

impl Registry {
    /// See what `link` leads to: an `index` or a `.zip`. A link without a scheme gets `https://`.
    pub async fn look_at_link(&self, link: &str) -> Result<Candidate, LookError> {
        let url = InstallSource::parse_link(link).ok_or(LookError::NotALink)?;
        let code = self.inner.download(&url).await?;

        self.look_at(InstallSource::Link(url), code).await
    }

    /// See what is in a file the user picked: an `index` that imports nothing of its own, or a `.zip`.
    pub async fn look_at_file(&self, name: String, contents: Vec<u8>) -> Result<Candidate, LookError> {
        let source = InstallSource::File(name.clone());
        let unpacked = compile::on_deep_stack(move || Package::from_file(&name, &contents)).await;
        let package = unpacked.map_err(BuildError::from)?.map_err(BuildError::from)?;
        let code = Code::build(package).await?;

        self.look_at(source, code).await
    }

    async fn look_at(&self, source: InstallSource, code: Code) -> Result<Candidate, LookError> {
        let permit = self.inner.look_permit().await?;
        let manifest = self.inner.describe(&code, permit).await?;

        Ok(Candidate::new(&self.inner.ledger.snapshot(), source, manifest, code))
    }
}
