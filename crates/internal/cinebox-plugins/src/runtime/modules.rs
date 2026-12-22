//! What `import` finds: the files of the plugin, and the modules built into the app.

use std::sync::Arc;

use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Error, Module, Result};

use crate::bundle::{API_MODULE, Bundle, Import};
use crate::host::NativeModule;

/// Sets the globals of the web platform.
pub(super) const WEB_MODULE: &str = "cinebox:web";
/// Exports what the app calls.
pub(super) const BRIDGE_MODULE: &str = "cinebox:bridge";
const NATIVE_MODULE: &str = "cinebox:native";

const SCRIPTS: [(&str, &str); 26] = [
    (API_MODULE, include_str!("../js/cinebox.js")),
    ("cinebox:api/binary", include_str!("../js/api/binary.js")),
    ("cinebox:api/crypto", include_str!("../js/api/crypto.js")),
    ("cinebox:api/definition", include_str!("../js/api/definition.js")),
    ("cinebox:api/html", include_str!("../js/api/html.js")),
    ("cinebox:api/later", include_str!("../js/api/later.js")),
    ("cinebox:api/login", include_str!("../js/api/login.js")),
    ("cinebox:api/settings", include_str!("../js/api/settings.js")),
    ("cinebox:api/storage", include_str!("../js/api/storage.js")),
    ("cinebox:api/tmdb", include_str!("../js/api/tmdb.js")),
    ("cinebox:api/xml", include_str!("../js/api/xml.js")),
    (BRIDGE_MODULE, include_str!("../js/bridge.js")),
    ("cinebox:bridge/describe", include_str!("../js/bridge/describe.js")),
    ("cinebox:bridge/invoke", include_str!("../js/bridge/invoke.js")),
    ("cinebox:calls", include_str!("../js/calls.js")),
    (WEB_MODULE, include_str!("../js/web.js")),
    ("cinebox:web/abort", include_str!("../js/web/abort.js")),
    ("cinebox:web/bytes", include_str!("../js/web/bytes.js")),
    ("cinebox:web/console", include_str!("../js/web/console.js")),
    ("cinebox:web/encoding", include_str!("../js/web/encoding.js")),
    ("cinebox:web/fetch", include_str!("../js/web/fetch.js")),
    ("cinebox:web/headers", include_str!("../js/web/headers.js")),
    ("cinebox:web/response", include_str!("../js/web/response.js")),
    ("cinebox:web/search-params", include_str!("../js/web/search-params.js")),
    ("cinebox:web/timers", include_str!("../js/web/timers.js")),
    ("cinebox:web/url", include_str!("../js/web/url.js")),
];

pub(super) struct Modules(pub(super) Arc<Bundle>);

impl Resolver for Modules {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        // `base` is the file the `import` is written in, whoever runs it. Code made by `eval` counts as "<input>".
        // A file of the plugin gets nothing by its name: "cinebox" has no `:`, so a stored file could be called that.
        let is_from_plugin = self.0.code(base).is_some();
        let is_internal = !is_from_plugin && is_built_in(base) && is_built_in(name);

        if is_internal || name == API_MODULE {
            return Ok(name.to_owned());
        }

        let import = Import { from: base, specifier: name };
        self.0.resolve(import).ok_or_else(|| Error::new_resolving(base, name))
    }
}

impl Loader for Modules {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        // An import with attributes asks for a loaded module once more. A built-in one must not get a second copy.
        if is_built_in(name) && attributes.is_none() {
            return declare_built_in(ctx, name);
        }

        let code = self.0.code(name).ok_or_else(|| Error::new_loading(name))?;
        Module::declare(ctx.clone(), name, code)
    }
}

fn script(name: &str) -> Option<&'static str> {
    SCRIPTS.iter().find(|(known, _)| *known == name).map(|(_, code)| *code)
}

fn is_built_in(name: &str) -> bool {
    name == NATIVE_MODULE || script(name).is_some()
}

pub(super) fn declare_built_in<'js>(ctx: &Ctx<'js>, name: &str) -> Result<Module<'js, Declared>> {
    if name == NATIVE_MODULE {
        return Module::declare_def::<NativeModule, _>(ctx.clone(), name);
    }

    let code = script(name).ok_or_else(|| Error::new_loading(name))?;
    Module::declare(ctx.clone(), name, code)
}
