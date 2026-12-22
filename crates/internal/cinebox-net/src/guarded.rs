//! Requests made on behalf of plugins: they reach the internet, never the user's own network.

use std::collections::HashMap;
use std::error::Error;
use std::iter;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{Method, Request, Response};
use tokio::runtime::{self, Handle};
use tracing::warn;

use crate::address::{is_internet_answer, is_internet_host};
use crate::client::{Causes, is_transport_error};
use crate::doh::DohResolve;
use crate::{NetConfig, USER_AGENT, proxy};

static CLIENTS: OnceLock<Mutex<HashMap<ClientKey, GuardedClient>>> = OnceLock::new();

/// How far a request may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Public addresses only, over the system proxy and the DNS bypass as [`crate::send_resilient`] does.
    Internet,

    /// Any address, the local network included, and always directly. Only for an address the user typed in.
    Anywhere,
}

/// Why a guarded request got no answer. Carries no url: it may hold a token.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GuardedError {
    /// The host is, or resolves to, an address on this machine or the local network.
    #[error("{0} is not a public address")]
    Local(String),

    #[error("the request failed")]
    Request(#[source] reqwest::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Route {
    /// The system proxy when it is on, system DNS, public addresses only.
    System,

    /// Direct, DNS over HTTPS, public addresses only.
    Doh,

    /// Direct, system DNS, any address.
    Open,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ClientKey {
    net: NetConfig,
    connect_timeout: Duration,
    route: Route,

    // The connections a client keeps open live on the runtime that opened them, and die with it.
    runtime: runtime::Id,
}

#[derive(Clone)]
struct GuardedClient {
    client: reqwest::Client,
    proxy_hosts: Arc<[String]>,
}

struct SystemResolve;

struct PublicOnly {
    resolver: Arc<dyn Resolve>,
    proxy_hosts: Arc<[String]>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0} resolves only to local addresses")]
struct LocalAnswer(String);

impl Resolve for SystemResolve {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str().to_owned(), 0)).await?;

            Ok(Box::new(found) as Addrs)
        })
    }
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let answer = self.resolver.resolve(name);

        // reqwest resolves the proxy through this hook too, by its name as the user wrote it. A proxy usually is on the
        // local network.
        if self.proxy_hosts.iter().any(|proxy| proxy.eq_ignore_ascii_case(&host)) {
            return answer;
        }

        Box::pin(async move {
            // reqwest connects only to what is given here, so a local address that is left out cannot be reached.
            let addrs: Vec<SocketAddr> = answer.await?.filter(|addr| is_internet_answer(addr.ip())).collect();

            if addrs.is_empty() {
                return Err(LocalAnswer(host).into());
            }

            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

fn cache() -> &'static Mutex<HashMap<ClientKey, GuardedClient>> {
    CLIENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn guarded_resolver(key: &ClientKey) -> Option<Arc<dyn Resolve>> {
    match key.route {
        Route::System => Some(Arc::new(SystemResolve)),
        Route::Doh => match DohResolve::new(&key.net.custom_doh_url).await {
            Some(resolver) => Some(Arc::new(resolver)),
            None => Some(Arc::new(SystemResolve)),
        },
        Route::Open => None,
    }
}

async fn build_client(key: &ClientKey) -> Result<GuardedClient, reqwest::Error> {
    let named = reqwest::Client::builder().user_agent(USER_AGENT);
    let bare = named.connect_timeout(key.connect_timeout).redirect(Policy::none());

    let is_proxied = key.route == Route::System && key.net.use_system_proxy;
    let builder = if is_proxied { proxy::with_system_proxy(bare) } else { bare.no_proxy() };
    let proxy_hosts: Arc<[String]> = if is_proxied { proxy::proxy_hosts().into() } else { Arc::default() };

    let Some(resolver) = guarded_resolver(key).await else {
        return Ok(GuardedClient { client: builder.build()?, proxy_hosts });
    };

    let guard = PublicOnly { resolver, proxy_hosts: Arc::clone(&proxy_hosts) };

    Ok(GuardedClient { client: builder.dns_resolver(Arc::new(guard)).build()?, proxy_hosts })
}

async fn guarded_client(
    net: &NetConfig,
    connect_timeout: Duration,
    route: Route,
) -> Result<GuardedClient, GuardedError> {
    let key = ClientKey { net: net.clone(), connect_timeout, route, runtime: Handle::current().id() };

    // A poisoned cache is passed by, here and below: the request goes out through a client built for it alone.
    let cached = cache().lock().ok().and_then(|clients| clients.get(&key).cloned());

    if let Some(client) = cached {
        return Ok(client);
    }

    let built = build_client(&key).await.map_err(GuardedError::Request)?;

    let Ok(mut clients) = cache().lock() else { return Ok(built) };

    Ok(clients.entry(key).or_insert(built).clone())
}

fn repeated(request: &Request) -> Option<Request> {
    // Anything but a read may have been carried out before the first attempt failed.
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return None;
    }

    request.try_clone()
}

fn into_guarded(error: reqwest::Error) -> GuardedError {
    let mut causes = iter::successors(error.source(), |&cause| cause.source());
    let local = causes.find_map(|cause| cause.downcast_ref::<LocalAnswer>());

    match local {
        Some(LocalAnswer(host)) => GuardedError::Local(host.clone()),
        None => GuardedError::Request(error.without_url()),
    }
}

async fn send_to_internet(
    net: &NetConfig,
    connect_timeout: Duration,
    request: Request,
) -> Result<Response, GuardedError> {
    let host = request.url().host_str().unwrap_or_default().to_owned();

    if !is_internet_host(&host) {
        return Err(GuardedError::Local(host));
    }

    let route = if net.dns_bypass && !net.use_system_proxy { Route::Doh } else { Route::System };
    let primary = guarded_client(net, connect_timeout, route).await?;

    // The proxy's own name skips the address check when it is resolved, so nobody may ask for it by url. Both `host`
    // and the names of the proxies are in lower case.
    if primary.proxy_hosts.contains(&host) {
        return Err(GuardedError::Local(host));
    }

    let has_fallback = net.dns_bypass && net.use_system_proxy;
    let fallback = if has_fallback { repeated(&request) } else { None };

    let error = match primary.client.execute(request).await {
        Ok(response) => return Ok(response),
        Err(error) => error,
    };

    let Some(fallback) = fallback.filter(|_| is_transport_error(&error)) else { return Err(into_guarded(error)) };

    warn!(error = %Causes(&error.without_url()), "plugin request failed; retrying directly via DoH");
    let direct = guarded_client(net, connect_timeout, Route::Doh).await?;

    direct.client.execute(fallback).await.map_err(into_guarded)
}

/// Send one request without following redirects: the caller decides about every `Location`.
///
/// With [`Reach::Internet`] the host in the url is checked, and so is every address it resolves to. Behind a proxy it
/// is the proxy that resolves the name, so there only the url is checked.
///
/// A proxy that fails is retried directly over DoH, but only for GET and HEAD: anything else may have been carried out.
///
/// # Errors
///
/// [`GuardedError::Local`] for a refused address, otherwise the error of the last attempted path.
pub async fn send_guarded(
    net: &NetConfig,
    connect_timeout: Duration,
    request: Request,
    reach: Reach,
) -> Result<Response, GuardedError> {
    match reach {
        Reach::Internet => send_to_internet(net, connect_timeout, request).await,
        Reach::Anywhere => {
            let open = guarded_client(net, connect_timeout, Route::Open).await?;

            open.client.execute(request).await.map_err(into_guarded)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(2);

    struct Fixed(SocketAddr);

    impl Resolve for Fixed {
        fn resolve(&self, _name: Name) -> Resolving {
            let addrs: Addrs = Box::new(iter::once(self.0));

            Box::pin(std::future::ready(Ok(addrs)))
        }
    }

    fn guard_answering(addr: [u8; 4], proxy_hosts: &[&str]) -> PublicOnly {
        let hosts: Vec<String> = proxy_hosts.iter().map(|host| (*host).to_owned()).collect();

        PublicOnly { resolver: Arc::new(Fixed((addr, 1).into())), proxy_hosts: hosts.into() }
    }

    fn client_answering(addr: [u8; 4], proxy_hosts: &[&str]) -> reqwest::Client {
        let guard = guard_answering(addr, proxy_hosts);

        reqwest::Client::builder().no_proxy().connect_timeout(TIMEOUT).dns_resolver(Arc::new(guard)).build().unwrap()
    }

    #[tokio::test]
    async fn a_name_that_resolves_to_the_local_network_is_refused() {
        let client = client_answering([192, 168, 0, 1], &[]);

        let error = client.get("http://rebound.example.com/").send().await.map_err(into_guarded);

        assert!(matches!(error, Err(GuardedError::Local(host)) if host == "rebound.example.com"));
    }

    #[tokio::test]
    async fn the_proxy_itself_may_be_local() {
        let client = client_answering([127, 0, 0, 1], &["proxy.example.com"]);

        let error = client.get("http://proxy.example.com/").send().await.map_err(into_guarded);

        assert!(matches!(error, Err(GuardedError::Request(_))), "nothing listens there, but the address is allowed");
    }

    #[tokio::test]
    async fn the_proxy_is_known_however_its_name_is_written() {
        let guard = guard_answering([127, 0, 0, 1], &["localhost"]);

        assert!(guard.resolve("LocalHost".parse().unwrap()).await.is_ok());
        assert!(guard.resolve("LocalHost.example.com".parse().unwrap()).await.is_err());
    }

    #[tokio::test]
    async fn nobody_may_ask_for_the_proxy_by_url() {
        let net = NetConfig { use_system_proxy: true, custom_doh_url: "test".to_owned(), ..NetConfig::default() };
        let runtime = Handle::current().id();
        let key = ClientKey { net: net.clone(), connect_timeout: TIMEOUT, route: Route::System, runtime };
        let client = client_answering([127, 0, 0, 1], &["proxy.example.com"]);
        let proxy_hosts = Arc::new(["proxy.example.com".to_owned()]);
        cache().lock().unwrap().insert(key, GuardedClient { client, proxy_hosts });

        let request = Request::new(Method::GET, "http://Proxy.example.com/".parse().unwrap());
        let error = send_guarded(&net, TIMEOUT, request, Reach::Internet).await;

        assert!(matches!(error, Err(GuardedError::Local(host)) if host == "proxy.example.com"));
    }

    #[tokio::test]
    async fn a_local_literal_is_refused_before_sending() {
        let request = Request::new(Method::GET, "http://127.0.0.1:1/".parse().unwrap());

        let error = send_guarded(&NetConfig::direct(), TIMEOUT, request, Reach::Internet).await;

        assert!(matches!(error, Err(GuardedError::Local(host)) if host == "127.0.0.1"));
    }

    #[test]
    fn runtimes_do_not_share_connections() {
        let net = NetConfig { custom_doh_url: "two runtimes".to_owned(), ..NetConfig::direct() };
        let runtimes = [(); 2].map(|()| runtime::Runtime::new().unwrap());

        for runtime in runtimes.iter().chain(&runtimes) {
            runtime.block_on(guarded_client(&net, TIMEOUT, Route::Open)).unwrap();
        }

        let clients = cache().lock().unwrap();

        assert_eq!(clients.keys().filter(|key| key.net == net).count(), runtimes.len());
    }

    #[test]
    fn only_reads_are_sent_twice() {
        let request = |method| Request::new(method, "http://example.com/".parse().unwrap());

        assert!(repeated(&request(Method::GET)).is_some());
        assert!(repeated(&request(Method::HEAD)).is_some());
        assert!(repeated(&request(Method::POST)).is_none());
        assert!(repeated(&request(Method::PUT)).is_none());
    }
}
