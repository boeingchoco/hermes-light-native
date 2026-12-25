//! Signing in, and keeping the credential of a connection fresh.
//!
//! Passwords go through the gateway's native-app flow (PKCE), so the client only ever keeps bearer
//! tokens: no web view, no cookies, no stored password.

use crate::endpoint::Endpoint;
use crate::error::{BadAddress, Error, Result};
use crate::http::{self, Http};
use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use ring::rand::SecureRandom as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use url::Url;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Credential {
    #[default]
    None,
    /// The gateway's static session token.
    Token(String),
    Bearer {
        access: String,
        /// Empty when the provider gives none. The sign-in then ends with `access`.
        refresh: String,
        provider: String,
        /// Epoch seconds, by the clock of the server.
        expires_at: i64,
        user: String,
        login_id: Option<String>,
    },
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credential::None => f.write_str("None"),
            Credential::Token(_) => f.write_str("Token(***)"),
            Credential::Bearer { provider, user, expires_at, .. } => (f.debug_struct("Bearer"))
                .field("provider", provider)
                .field("user", user)
                .field("expires_at", expires_at)
                .finish_non_exhaustive(),
        }
    }
}

/// What a gateway says about itself before anyone signed in.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub version: String,
    pub auth_required: bool,
    /// Empty when only a session token opens this gateway.
    pub providers: Vec<Provider>,
    /// Providers without a password form can be used through the system browser.
    pub native_pkce: bool,
    pub install_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    pub name: String,
    pub display_name: String,
    pub supports_password: bool,
}

/// Runs `work` on the tokio runtime. Dropping the returned future stops the work.
pub(crate) async fn on<T, F>(rt: &Handle, work: F) -> Result<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T>> + Send + 'static,
{
    let mut task = Task(rt.spawn(work));
    (&mut task.0).await.map_err(|_| Error::Cancelled)?
}

/// A spawned task that ends with its owner.
pub(crate) struct Task<T>(pub tokio::task::JoinHandle<T>);

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub async fn probe(rt: &Handle, ep: &Endpoint) -> Result<Probe> {
    let ep = ep.clone();
    on(rt, async move {
        let http = Http::new(&ep)?;
        let (status, body) = http.exchange(Method::GET, "/api/status", None).await?;
        let Some(auth_required) = body["auth_required"].as_bool() else {
            return Err(if status.is_success() || status == StatusCode::NOT_FOUND {
                Error::Address(BadAddress::NoGateway)
            } else {
                Error::http(status.as_u16(), &body)
            });
        };
        let mut probe = Probe {
            version: text(&body["version"]),
            auth_required,
            native_pkce: list(&body["auth_flows"]).iter().any(|flow| flow == "native_pkce"),
            install_id: body["install_id"].as_str().map(str::to_owned),
            providers: Vec::new(),
        };
        // An ungated gateway may list providers in its status although none of them opens it.
        if auth_required {
            let (status, body) = http.exchange(Method::GET, "/api/auth/providers", None).await?;
            if !status.is_success() {
                return Err(Error::http(status.as_u16(), &body));
            }
            probe.providers = (list(&body["providers"]).iter())
                .map(|p| Provider {
                    name: text(&p["name"]),
                    display_name: text(&p["display_name"]),
                    supports_password: p["supports_password"] == true,
                })
                .collect();
            if !probe.providers.is_empty() && !probe.native_pkce {
                return Err(Error::Incompatible("This gateway has no sign-in for apps. Update Hermes there.".into()));
            }
        }
        Ok(probe)
    })
    .await
}

pub async fn sign_in_token(rt: &Handle, ep: &Endpoint, token: &str) -> Result<Credential> {
    let (ep, credential) = (ep.clone(), Credential::Token(token.trim().to_owned()));
    on(rt, async move { verified(&Http::new(&ep)?, credential).await }).await
}

pub async fn sign_in_password(
    rt: &Handle,
    ep: &Endpoint,
    provider: &str,
    user: &str,
    password: &str,
) -> Result<Credential> {
    let (ep, provider) = (ep.clone(), provider.to_owned());
    let (user, password) = (user.to_owned(), password.to_owned());
    on(rt, async move {
        let http = Http::new(&ep)?;
        // Nothing listens there: the code is read from the answer, not from a redirect.
        let flow = Flow::new("http://127.0.0.1:5555/callback")?;
        // `public_host_hop` keeps the sign-in on the typed address. Without it the gateway may send
        // it to its public name, and the password would go to another host.
        let start = http.request(Method::GET, &format!("{}&public_host_hop=1", flow.path(&provider)));
        let response = http::send_unchecked(start).await?;
        if !response.status().is_redirection() {
            return Err(http::refused(response).await);
        }
        let from_gateway = response.headers().get(LOCATION).is_some_and(|to| to.as_bytes().ends_with(b"/login"));
        let cookie = (response.headers().get_all(SET_COOKIE).iter())
            .filter_map(|cookie| cookie.to_str().ok()?.split(';').next())
            .find(|pair| pair.split('=').next().is_some_and(|name| name.contains("hermes_session_pkce")))
            .map(str::to_owned);
        let Some(cookie) = cookie else {
            return Err(if from_gateway {
                Error::Protocol("the sign-in gave no cookie".into())
            } else {
                Error::ProxySignIn
            });
        };

        let body = json!({"provider": provider, "username": user, "password": password});
        let login = http.request(Method::POST, "/auth/password-login").header(COOKIE, cookie);
        let (status, body) = http::read(http::send(http::json_body(login, &body)).await?).await?;
        match status {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => return Err(Error::BadCredentials),
            _ => return Err(Error::http(status.as_u16(), &body)),
        }
        let next = body["next"].as_str().and_then(|next| Url::parse(next).ok());
        let code = next.as_ref().and_then(|next| flow.code(next));
        let code = code.ok_or_else(|| Error::Protocol("the sign-in gave no code".into()))?;
        verified(&http, flow.redeem(&http, &code).await?).await
    })
    .await
}

/// Opens the provider's page in the system browser and waits for the redirect to this PC.
pub async fn sign_in_browser(
    rt: &Handle,
    ep: &Endpoint,
    provider: &str,
    open: impl FnOnce(&str) + Send + 'static,
) -> Result<Credential> {
    let (ep, provider) = (ep.clone(), provider.to_owned());
    on(rt, async move {
        let http = Http::new(&ep)?;
        let failed = |e: std::io::Error| Error::Network(e.to_string());
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        let flow = Flow::new(&format!("http://127.0.0.1:{port}/callback"))?;
        open(&ep.url(&flow.path(&provider)));
        let code = tokio::time::timeout(Duration::from_secs(300), flow.wait(&listener));
        let code = code.await.map_err(|_| Error::Timeout)??;
        verified(&http, flow.redeem(&http, &code).await?).await
    })
    .await
}

/// Checks the credential and opens the live socket once: a proxy that blocks it passes every plain
/// HTTP check. Returns the server version and the credential, which may have been renewed.
pub async fn test_connection(rt: &Handle, ep: &Endpoint, cred: &Credential) -> Result<(String, Credential)> {
    let (ep, cred) = (ep.clone(), cred.clone());
    on(rt, async move {
        let keeper = Keeper::new(Http::new(&ep)?, cred, |_| {});
        keeper.check().await?;
        let version = crate::rpc::dial(&keeper).await?.into_version();
        Ok((version, keeper.current(None).await?))
    })
    .await
}

/// Ends the login on the server as far as it allows. The caller forgets the credential in any case.
pub async fn sign_out(rt: &Handle, ep: &Endpoint, cred: &Credential) {
    let Credential::Bearer { access, refresh, provider, login_id, .. } = cred.clone() else {
        return;
    };
    let ep = ep.clone();
    let done = on(rt, async move {
        let http = Http::new(&ep)?;
        // Only the Webapp of a gateway gives its logins an id, and it takes no request without one.
        if let Some(login_id) = login_id {
            let body = json!({"login_id": login_id, "token": refresh, "access_token": access});
            let (_, answer) = http.exchange(Method::POST, "/auth/native/logout", Some(&body)).await?;
            if answer["revoked"] == true {
                return Ok(());
            }
        }
        // `hermes serve` revokes only a login it finds in its cookies.
        let cookies = login_cookies(&ep, &[("at", &access), ("rt", &refresh), ("provider", &provider)]);
        http::send_unchecked(http.request(Method::POST, "/auth/logout").header(COOKIE, cookies)).await.map(drop)
    });
    if let Err(error) = done.await {
        log::info!("sign-out on the server failed: {}", error.reason());
    }
}

/// A login in the cookies of `hermes serve`. Behind HTTPS their names say whether the server knows a path in front of
/// it. A proxy need not tell it about the one in the address, so then both names are given.
fn login_cookies(ep: &Endpoint, login: &[(&str, &str)]) -> String {
    let prefixes: &[&str] = match (ep.base.starts_with("https://"), ep.host().contains('/')) {
        (false, _) => &[""],
        (true, false) => &["__Host-"],
        (true, true) => &["__Secure-", "__Host-"],
    };
    let cookies = prefixes
        .iter()
        .flat_map(|prefix| login.iter().map(move |(name, value)| format!("{prefix}hermes_session_{name}={value}")));
    cookies.collect::<Vec<_>>().join("; ")
}

/// One run of the native-app sign-in.
struct Flow {
    verifier: String,
    state: String,
    redirect: String,
}

impl Flow {
    fn new(redirect: &str) -> Result<Flow> {
        Ok(Flow { verifier: random_text(32)?, state: random_text(24)?, redirect: redirect.to_owned() })
    }

    fn path(&self, provider: &str) -> String {
        let challenge = ring::digest::digest(&ring::digest::SHA256, self.verifier.as_bytes());
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("code_challenge", &BASE64_URL_SAFE_NO_PAD.encode(challenge))
            .append_pair("code_challenge_method", "S256")
            .append_pair("redirect_uri", &self.redirect)
            .append_pair("state", &self.state)
            .append_pair("provider", provider)
            .finish();
        format!("/auth/native/authorize?{query}")
    }

    /// The one-time code, if `url` is the answer to this very sign-in.
    fn code(&self, url: &Url) -> Option<String> {
        let get = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
        (url.as_str().starts_with(&self.redirect) && get("state").as_deref() == Some(&self.state))
            .then(|| get("code"))?
    }

    async fn redeem(&self, http: &Http, code: &str) -> Result<Credential> {
        let body = json!({"code": code, "code_verifier": self.verifier});
        let (status, body) = tokens(http, "/auth/native/token", &body).await?;
        if !status.is_success() {
            return Err(Error::http(status.as_u16(), &body));
        }
        bearer(&body, None)
    }

    /// Serves the loopback address until the browser comes back with a code.
    async fn wait(&self, listener: &TcpListener) -> Result<String> {
        // A browser may open spare connections that never send a request. The real one does not wait for them.
        let mut open = FuturesUnordered::new();
        loop {
            tokio::select! {
                connection = listener.accept() => match connection {
                    Ok((stream, _)) => open.push(tokio::time::timeout(Duration::from_secs(5), self.serve(stream))),
                    // Out of sockets, for example. That does not pass at once.
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                },
                Some(answer) = open.next() => if let Ok(Ok(Some(result))) = answer {
                    return result;
                },
            }
        }
    }

    async fn serve(&self, stream: TcpStream) -> std::io::Result<Option<Result<String>>> {
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        tokio::io::AsyncReadExt::take(&mut stream, 8192).read_line(&mut line).await?;
        let target = line.strip_prefix("GET ").and_then(|rest| rest.split(' ').next()).unwrap_or_default();
        let url = Url::parse(&format!("http://127.0.0.1{target}")).ok().filter(|url| url.path() == "/callback");
        let get = |name: &str| url.as_ref()?.query_pairs().find(|(key, _)| key == name).map(|(_, v)| v.into_owned());
        let (status, page, result) = match (&url, get("state").as_deref() == Some(&self.state)) {
            (None, _) => ("404 Not Found", "Not found.", None),
            (_, false) => ("400 Bad Request", "This is not the sign-in that was started here.", None),
            _ => match (get("code"), get("error").as_deref()) {
                (Some(code), None) => ("200 OK", "You are signed in. You can close this tab.", Some(Ok(code))),
                (_, Some("access_denied")) => {
                    ("200 OK", "Cancelled. You can close this tab.", Some(Err(Error::Cancelled)))
                }
                _ => ("200 OK", "The sign-in failed. You can close this tab.", Some(Err(Error::BadCredentials))),
            },
        };
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        stream.write_all(answer.as_bytes()).await?;
        stream.shutdown().await?;
        Ok(result)
    }
}

fn random_text(bytes: usize) -> Result<String> {
    let mut buffer = vec![0; bytes];
    ring::rand::SystemRandom::new().fill(&mut buffer).map_err(|_| Error::Protocol("no random numbers".into()))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(buffer))
}

/// A successful sign-in is no proof: a gateway may hand out tokens that open nothing.
async fn verified(http: &Http, credential: Credential) -> Result<Credential> {
    let response = http::send(authorize(http.request(Method::GET, "/api/auth/me"), &credential)).await?;
    match response.status() {
        StatusCode::OK => Ok(credential),
        StatusCode::UNAUTHORIZED => Err(Error::BadCredentials),
        _ => Err(http::refused(response).await),
    }
}

pub(crate) fn authorize(request: RequestBuilder, credential: &Credential) -> RequestBuilder {
    match credential {
        Credential::None => request,
        // Its own header leaves `Authorization` to a proxy that wants basic auth.
        Credential::Token(token) => match reqwest::header::HeaderValue::from_str(token) {
            Ok(mut value) => {
                value.set_sensitive(true);
                request.header("X-Hermes-Session-Token", value)
            }
            Err(_) => request,
        },
        Credential::Bearer { access, .. } => request.bearer_auth(access),
    }
}

/// Asks for tokens. Signing out later needs the id of the login: a gateway from v1.1.1 on names it in a header,
/// v1.1.0 in the body.
async fn tokens(http: &Http, path: &str, body: &Value) -> Result<(StatusCode, Value)> {
    let response = http::send(http::json_body(http.request(Method::POST, path), body)).await?;
    let login = response.headers().get("X-Hermes-Login-Id").and_then(|id| id.to_str().ok()).map(str::to_owned);
    let (status, mut body) = http::read(response).await?;
    if let (Some(login), Some(body)) = (login, body.as_object_mut()) {
        body.insert("login_id".into(), login.into());
    }
    Ok((status, body))
}

/// Reads a token answer. `old` fills what a refresh leaves out.
fn bearer(body: &Value, old: Option<&Credential>) -> Result<Credential> {
    let field = |name: &str| body[name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let access = field("access_token").ok_or_else(|| Error::Protocol("the sign-in gave no token".into()))?;
    let (old_refresh, old_provider, old_user, old_login) = match old.cloned() {
        Some(Credential::Bearer { refresh, provider, user, login_id, .. }) => (refresh, provider, user, login_id),
        _ => Default::default(),
    };
    Ok(Credential::Bearer {
        access,
        refresh: field("refresh_token").unwrap_or(old_refresh),
        provider: field("provider").unwrap_or(old_provider),
        expires_at: body["expires_at"].as_i64().unwrap_or_default(),
        user: field("user_id").unwrap_or(old_user),
        login_id: field("login_id").or(old_login),
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// When to renew a token that was just received. A PC clock that is wrong by more than the lifetime
/// must not cause a renewal per request: then only a 401 renews.
fn refresh_time(expires_at: i64, now: i64) -> i64 {
    match expires_at - now {
        lifetime if lifetime <= 0 => i64::MAX,
        lifetime => expires_at - (lifetime / 4).min(60),
    }
}

/// The server will not renew this login again, whatever happens.
fn is_over(error: &Error) -> bool {
    matches!(error, Error::SignInRequired)
}

/// The credential of one connection. Every authorised request goes through it.
pub(crate) struct Keeper {
    pub http: Http,
    state: Mutex<(Credential, i64)>,
    /// Two renewals with the same token look like theft to some providers.
    renewing: tokio::sync::Mutex<()>,
    /// The last renewal that failed. Those who waited for it do not all try again in a row, and once the server
    /// said that the login is over nobody does.
    failed: Mutex<Option<(Instant, Error)>>,
    changed: Box<dyn Fn(Credential) + Send + Sync>,
}

impl Keeper {
    pub fn new(
        http: Http,
        credential: Credential,
        changed: impl Fn(Credential) + Send + Sync + 'static,
    ) -> Arc<Keeper> {
        let refresh_at = match &credential {
            Credential::Bearer { expires_at, refresh, .. } if *expires_at > 0 && !refresh.is_empty() => expires_at - 60,
            _ => i64::MAX, // Used until the server refuses it.
        };
        Arc::new(Keeper {
            http,
            state: Mutex::new((credential, refresh_at)),
            renewing: tokio::sync::Mutex::new(()),
            failed: Mutex::new(None),
            changed: Box::new(changed),
        })
    }

    /// The credential to use now. `refused` is an access token the server just answered with 401.
    pub async fn current(self: &Arc<Self>, refused: Option<&str>) -> Result<Credential> {
        if self.failed.lock().as_ref().is_some_and(|(_, error)| is_over(error)) {
            return Err(Error::SignInRequired);
        }
        if let Some(credential) = self.usable(refused) {
            return Ok(credential);
        }
        let (keeper, refused) = (self.clone(), refused.map(str::to_owned));
        // On its own task: a caller that gives up must not lose the new refresh token.
        let renewal = tokio::spawn(async move { keeper.renew(refused.as_deref()).await });
        renewal.await.map_err(|_| Error::Cancelled)?
    }

    fn usable(&self, refused: Option<&str>) -> Option<Credential> {
        let (credential, refresh_at) = &*self.state.lock();
        let stale = match (credential, refused) {
            (Credential::Bearer { access, .. }, Some(refused)) => access == refused,
            (Credential::Bearer { .. }, None) => now() >= *refresh_at,
            (_, refused) => refused.is_some(),
        };
        (!stale).then(|| credential.clone())
    }

    async fn renew(&self, refused: Option<&str>) -> Result<Credential> {
        let _only_one = self.renewing.lock().await;
        if let Some(credential) = self.usable(refused) {
            return Ok(credential); // Another caller renewed it meanwhile.
        }
        let old = self.state.lock().0.clone();
        let Credential::Bearer { refresh, provider, expires_at, .. } = &old else {
            return Err(Error::SignInRequired);
        };
        // The old token may still work for a minute.
        let give_up = |error: Error| {
            if refused.is_none() && error.is_transient() && now() < *expires_at { Ok(old.clone()) } else { Err(error) }
        };
        let failed = self.failed.lock().clone();
        if let Some((_, error)) = failed.filter(|(at, error)| is_over(error) || at.elapsed() < Duration::from_secs(5)) {
            return give_up(error);
        }
        let body = json!({"refresh_token": refresh, "provider": provider});
        let answer = match refresh.as_str() {
            "" => Err(Error::SignInRequired),
            _ => tokens(&self.http, "/auth/native/refresh", &body).await,
        };
        let error = match answer {
            Ok((status, body)) if status.is_success() => {
                let fresh = bearer(&body, Some(&old))?;
                // First of all it is saved: from its first use on, the old one may be worthless.
                (self.changed)(fresh.clone());
                if let Credential::Bearer { expires_at, .. } = &fresh {
                    *self.state.lock() = (fresh.clone(), refresh_time(*expires_at, now()));
                }
                return Ok(fresh);
            }
            Ok((StatusCode::UNAUTHORIZED, _)) => Error::SignInRequired,
            Ok((status, body)) => Error::http(status.as_u16(), &body),
            Err(error) => error,
        };
        if error.is_transient() || is_over(&error) {
            *self.failed.lock() = Some((Instant::now(), error.clone()));
        }
        give_up(error)
    }

    pub(crate) async fn send_once(self: &Arc<Self>, build: impl FnOnce(&Http) -> RequestBuilder) -> Result<Response> {
        let credential = self.current(None).await?;
        http::send(authorize(build(&self.http), &credential)).await
    }

    /// Sends an authorised request, once more with a renewed token after a 401.
    pub async fn send(self: &Arc<Self>, build: impl Fn(&Http) -> RequestBuilder) -> Result<Response> {
        let mut refused = None;
        loop {
            let credential = self.current(refused.as_deref()).await?;
            let response = http::send(authorize(build(&self.http), &credential)).await?;
            if response.status() != StatusCode::UNAUTHORIZED {
                return Ok(response);
            }
            match credential {
                Credential::Bearer { access, .. } if refused.is_none() => refused = Some(access),
                _ => return Err(Error::SignInRequired),
            }
        }
    }

    /// The path of the live socket. Every dial needs a fresh single-use ticket: the address ends up in the logs of
    /// proxies, where a lasting secret has no place.
    pub async fn socket_path(self: &Arc<Self>) -> Result<String> {
        let encode = |secret: &str| utf8_percent_encode(secret, NON_ALPHANUMERIC).to_string();
        let ticket = match self.current(None).await? {
            Credential::None => return Ok("/api/ws".into()),
            Credential::Bearer { .. } => self.ticket().await?,
            Credential::Token(token) => match self.ticket().await {
                // A gateway without a sign-in gives no tickets, not even for its own token.
                Err(Error::SignInRequired) => {
                    self.check().await?;
                    return Ok(format!("/api/ws?token={}", encode(&token)));
                }
                ticket => ticket?,
            },
        };
        Ok(format!("/api/ws?ticket={}", encode(&ticket)))
    }

    async fn ticket(self: &Arc<Self>) -> Result<String> {
        let mut pauses = [250, 750].into_iter();
        loop {
            let error = match self.mint().await {
                Ok(ticket) => return Ok(ticket),
                Err(error) => error,
            };
            match pauses.next() {
                Some(pause) if error.is_transient() => tokio::time::sleep(Duration::from_millis(pause)).await,
                _ => return Err(error),
            }
        }
    }

    async fn mint(self: &Arc<Self>) -> Result<String> {
        let response = self.send(|http| http.request(Method::POST, "/api/auth/ws-ticket").body("")).await?;
        let (status, body) = http::read(response).await?;
        match body["ticket"].as_str() {
            Some(ticket) if status.is_success() => Ok(ticket.to_owned()),
            _ => Err(Error::http(status.as_u16(), &body)),
        }
    }

    /// Whether the credential still opens the REST side.
    pub async fn check(self: &Arc<Self>) -> Result<()> {
        let response = self.send(|http| http.request(Method::GET, "/api/auth/me")).await?;
        if response.status().is_success() { Ok(()) } else { Err(http::refused(response).await) }
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(expires_at: i64) -> Credential {
        bearer(&json!({"access_token":"AT-secret","refresh_token":"RT-secret","expires_at":expires_at,"provider":"basic","user_id":"me"}), None)
            .unwrap()
    }

    type Requests = Arc<Mutex<Vec<String>>>;

    /// A gateway that answers each path with a status and a body, and the requests it got.
    async fn gateway(answer: impl Fn(&str) -> (u16, Value) + Send + 'static) -> (Endpoint, Requests) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
        let requests = Requests::default();
        let seen = requests.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 65536];
                let length = tokio::io::AsyncReadExt::read(&mut stream, &mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let (status, mut body) = answer(request.split(' ').nth(1).unwrap_or_default());
                seen.lock().push(request);
                // As a gateway from v1.1.1 on names the login.
                let login = body.as_object_mut().and_then(|body| body.remove("login header"));
                let login =
                    login.map_or_else(String::new, |id| format!("\r\nx-hermes-login-id: {}", id.as_str().unwrap()));
                let body = body.to_string();
                let length = body.len();
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close{login}");
                stream.write_all(format!("{head}\r\n\r\n{body}").as_bytes()).await.unwrap();
            }
        });
        (endpoint, requests)
    }

    fn keeper(
        endpoint: &Endpoint,
        login: Credential,
        changed: impl Fn(Credential) + Send + Sync + 'static,
    ) -> Arc<Keeper> {
        Keeper::new(Http::new(endpoint).unwrap(), login, changed)
    }

    fn paths(requests: &Requests) -> Vec<String> {
        requests.lock().iter().map(|request| request.split(' ').nth(1).unwrap().to_owned()).collect()
    }

    #[test]
    fn debug_output_has_no_secrets() {
        let shown = format!("{:?} {:?}", Credential::Token("T-secret".into()), login(5));
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("basic"));
    }

    #[test]
    fn a_refresh_keeps_what_the_answer_leaves_out() {
        let Credential::Bearer { access, refresh, provider, expires_at, .. } = login(5) else { panic!() };
        let old = Credential::Bearer {
            access,
            refresh,
            provider,
            expires_at,
            user: "me".into(),
            login_id: Some("L1".into()),
        };
        let fresh = bearer(&json!({"access_token":"A2","refresh_token":"R2","expires_at":9}), Some(&old)).unwrap();
        let expected = Credential::Bearer {
            access: "A2".into(),
            refresh: "R2".into(),
            provider: "basic".into(),
            expires_at: 9,
            user: "me".into(),
            login_id: Some("L1".into()),
        };
        assert_eq!(fresh, expected);
        let fresh = bearer(&json!({"access_token":"A2","refresh_token":""}), Some(&old)).unwrap();
        assert!(matches!(fresh, Credential::Bearer { refresh, .. } if refresh == "RT-secret"));
        assert!(bearer(&json!({"access_token":"","refresh_token":"R2"}), Some(&old)).is_err());
    }

    #[tokio::test]
    async fn a_gateway_without_a_sign_in_for_apps_is_too_old() {
        let probe = async |flows: Value| {
            let answer = move |path: &str| match path {
                "/api/status" => (200, json!({"version": "1", "auth_required": true, "auth_flows": flows})),
                _ => (200, json!({"providers": [{"name": "github"}]})),
            };
            probe(&Handle::current(), &gateway(answer).await.0).await.map(|probe| probe.providers.len())
        };
        assert_eq!(probe(json!(["cookie", "native_pkce"])).await.unwrap(), 1);
        assert_eq!(probe(json!(["cookie"])).await.unwrap_err().reason(), "incompatible");
    }

    #[tokio::test]
    async fn a_login_without_a_refresh_token_lasts_as_long_as_its_access_token() {
        let body = json!({"access_token":"AT","refresh_token":"","expires_at":now() + 30,"provider":"oidc"});
        let login = bearer(&body, None).unwrap();
        let (endpoint, requests) = gateway(|_| (401, Value::Null)).await;
        let keeper = keeper(&endpoint, login.clone(), |_| {});
        assert_eq!(keeper.current(None).await.unwrap(), login, "it works to its end");
        assert_eq!(keeper.check().await.unwrap_err().reason(), "sign_in_required");
        assert_eq!(requests.lock().len(), 1, "there is nothing to renew it with");
    }

    #[tokio::test]
    async fn a_session_token_stays_out_of_the_address_where_tickets_exist() {
        let path = async |ticket: u16, me: u16| {
            let answer = move |path: &str| match path {
                "/api/auth/ws-ticket" => (ticket, json!({"ticket": "once"})),
                _ => (me, Value::Null),
            };
            let keeper = keeper(&gateway(answer).await.0, Credential::Token("a b".into()), |_| {});
            keeper.socket_path().await.map_err(|error| error.reason().to_owned())
        };
        assert_eq!(path(200, 200).await.unwrap(), "/api/ws?ticket=once");
        assert_eq!(path(401, 200).await.unwrap(), "/api/ws?token=a%20b", "a gateway without a sign-in");
        assert_eq!(path(401, 401).await.unwrap_err(), "sign_in_required", "a wrong token goes nowhere");
    }

    #[tokio::test]
    async fn a_refused_renewal_is_not_tried_again() {
        let (endpoint, requests) = gateway(|_| (401, Value::Null)).await;
        let keeper = keeper(&endpoint, login(now() + 3600), |_| panic!("nothing was renewed"));
        for _ in 0..3 {
            assert_eq!(keeper.check().await.unwrap_err().reason(), "sign_in_required");
        }
        assert_eq!(paths(&requests), ["/api/auth/me", "/auth/native/refresh"]);
    }

    #[tokio::test]
    async fn a_renewed_login_is_saved_before_it_is_used() {
        let fresh = json!({"access_token":"A2","refresh_token":"R2","expires_at":now() + 3600});
        let (endpoint, _) = gateway(move |_| (200, fresh.clone())).await;
        let in_use = Arc::new(Mutex::new(None::<Arc<Keeper>>));
        let (watched, seen) = (in_use.clone(), Arc::new(Mutex::new(Vec::new())));
        let saving = seen.clone();
        let keeper = keeper(&endpoint, login(now() - 5), move |fresh| {
            let used = watched.lock().as_ref().unwrap().state.lock().0.clone();
            saving.lock().push((fresh, used));
        });
        *in_use.lock() = Some(keeper.clone());
        let fresh = keeper.current(None).await.unwrap();
        let Credential::Bearer { access, .. } = &fresh else { panic!() };
        assert_eq!(access, "A2");
        let seen = std::mem::take(&mut *seen.lock());
        assert!(matches!(&seen[..], [(saved, used)] if *saved == fresh && *used != fresh));
        *in_use.lock() = None;
    }

    #[test]
    fn renewal_time_depends_on_the_lifetime() {
        assert_eq!(refresh_time(1_000 + 43_200, 1_000), 1_000 + 43_140); // 12 h: a minute before the end
        assert_eq!(refresh_time(1_060, 1_000), 1_045); // 60 s: not at once
        assert_eq!(refresh_time(500, 1_000), i64::MAX); // wrong clock: wait for a 401
    }

    #[test]
    fn stale_credentials_are_noticed() {
        let http = || Http::new(&Endpoint::parse("127.0.0.1:1").unwrap()).unwrap();
        let expired = Keeper::new(http(), login(now() - 5), |_| {});
        assert!(expired.usable(None).is_none());
        let valid = Keeper::new(http(), login(now() + 3600), |_| {});
        assert!(valid.usable(None).is_some());
        assert!(valid.usable(Some("AT-secret")).is_none());
        assert!(valid.usable(Some("an older token")).is_some());
        let token = Keeper::new(http(), Credential::Token("T".into()), |_| {});
        assert!(token.usable(None).is_some() && token.usable(Some("T")).is_none());
    }

    #[test]
    fn only_the_own_redirect_gives_a_code() {
        let flow = Flow::new("http://127.0.0.1:5555/callback").unwrap();
        let url = |text: String| Url::parse(&text).unwrap();
        assert_eq!(
            flow.code(&url(format!("http://127.0.0.1:5555/callback?code=C&state={}", flow.state))),
            Some("C".into())
        );
        assert_eq!(flow.code(&url("http://127.0.0.1:5555/callback?code=C&state=other".into())), None);
        assert_eq!(flow.code(&url(format!("http://evil/callback?code=C&state={}", flow.state))), None);
        let path = flow.path("a b");
        assert!(
            path.contains("provider=a+b") && path.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5555%2Fcallback")
        );
    }

    #[tokio::test]
    async fn the_login_is_named_in_a_header_or_in_the_body() {
        let id = |login: &Credential| match login {
            Credential::Bearer { login_id, .. } => login_id.clone(),
            _ => panic!(),
        };
        for (field, name) in [("login header", "native:new"), ("login_id", "native:old")] {
            let answer = json!({"access_token": "A2", "refresh_token": "R2", "expires_at": now() + 3600, field: name});
            let (endpoint, requests) = gateway(move |_| (200, answer.clone())).await;
            let flow = Flow::new("http://127.0.0.1:5555/callback").unwrap();
            let login = flow.redeem(&Http::new(&endpoint).unwrap(), "C").await.unwrap();
            assert_eq!(id(&login).as_deref(), Some(name));
            let renewed = keeper(&endpoint, login, |_| {}).renew(Some("A2")).await.unwrap();
            assert_eq!(id(&renewed).as_deref(), Some(name));
            assert_eq!(paths(&requests), ["/auth/native/token", "/auth/native/refresh"]);
        }
    }

    #[tokio::test]
    async fn signing_out_names_everything_the_server_needs() {
        let sign_out = async |login_id: Option<&str>, revoked: bool| {
            let mut login = login(5);
            let Credential::Bearer { login_id: id, .. } = &mut login else { panic!() };
            *id = login_id.map(str::to_owned);
            let (endpoint, requests) = gateway(move |_| (200, json!({"revoked": revoked}))).await;
            sign_out(&Handle::current(), &endpoint, &login).await;
            (paths(&requests), requests.lock().last().unwrap().clone())
        };
        let (paths, request) = sign_out(None, false).await;
        assert_eq!(paths, ["/auth/logout"]);
        assert!(
            request.contains("hermes_session_at=AT-secret; hermes_session_rt=RT-secret; hermes_session_provider=basic")
        );
        let (paths, request) = sign_out(Some("native:1"), true).await;
        assert_eq!(paths, ["/auth/native/logout"]);
        assert!(request.contains(r#""login_id":"native:1""#));
        assert_eq!(sign_out(Some("native:1"), false).await.0, ["/auth/native/logout", "/auth/logout"]);
    }

    #[test]
    fn a_login_has_every_cookie_name_the_server_may_look_for() {
        let cookies = |address: &str| login_cookies(&Endpoint::parse(address).unwrap(), &[("at", "A")]);
        assert_eq!(cookies("http://host/hermes"), "hermes_session_at=A");
        assert_eq!(cookies("https://host"), "__Host-hermes_session_at=A");
        assert_eq!(cookies("https://host/hermes"), "__Secure-hermes_session_at=A; __Host-hermes_session_at=A");
    }

    #[tokio::test]
    async fn idle_connections_do_not_hold_up_the_browser() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let flow = Flow::new(&format!("http://{address}/callback")).unwrap();
        let browser = async {
            let _spare = [TcpStream::connect(address).await.unwrap(), TcpStream::connect(address).await.unwrap()];
            let mut stream = TcpStream::connect(address).await.unwrap();
            let request = format!("GET /callback?code=C&state={} HTTP/1.1\r\nHost: x\r\n\r\n", flow.state);
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut page = String::new();
            tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut page).await.unwrap();
            page
        };
        let both = futures::future::join(flow.wait(&listener), browser);
        let (code, page) = tokio::time::timeout(Duration::from_secs(3), both).await.expect("it waited for them");
        assert_eq!(code.unwrap(), "C");
        assert!(page.contains("You are signed in"));
    }
}
