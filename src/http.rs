use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL, HOST, ORIGIN, WWW_AUTHENTICATE},
        uri::Authority,
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use axum_server::tls_rustls::{RustlsConfig, from_tcp_rustls};
use clap::Args;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::{sync::Semaphore, time::timeout};

use crate::{
    config::Catalog,
    coordination::{self, AgentContext},
    error::{Error, Result},
    mcp::ContextMcp,
    personal,
    storage::Storage,
    tokens::{Principal, Tokens, hash_if_valid},
};

const MAX_BODY_BYTES: usize = 128 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Args)]
pub struct Options {
    /// TCP address of the HTTPS listener.
    #[arg(long, default_value = "127.0.0.1:8443")]
    listen: SocketAddr,
    /// Accepted hostname or host:port, as used by the client. Repeat for multiple names.
    #[arg(long, required = true)]
    host: Vec<String>,
    /// PEM server certificate followed by any intermediate certificates.
    #[arg(long)]
    cert: PathBuf,
    /// PEM private key matching the server certificate.
    #[arg(long)]
    key: PathBuf,
}

#[derive(Args)]
pub struct LocalOptions {
    /// Loopback TCP address used by the reverse proxy.
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// Incoming Host forwarded by the reverse proxy. Repeat for multiple names.
    #[arg(long, required = true)]
    host: Vec<String>,
}

struct Auth {
    tokens: Tokens,
    slots: Arc<Semaphore>,
    hosts: Vec<Authority>,
}

struct AgentState {
    catalog: Arc<Catalog>,
    slots: Arc<Semaphore>,
}

impl AgentState {
    async fn run<T: Send + 'static>(
        self: Arc<Self>,
        operation: impl FnOnce(&Catalog) -> Result<T> + Send + 'static,
    ) -> std::result::Result<Json<T>, StatusCode> {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            operation(&self.catalog)
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map(Json)
        .map_err(|error| match error.code {
            "PROJECT_NOT_FOUND" | "PROFILE_NOT_FOUND" => StatusCode::NOT_FOUND,
            "INVALID_ARGUMENT" | "CONTENT_FILTERED" => StatusCode::BAD_REQUEST,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })
    }
}

pub async fn serve_tls(catalog: Catalog, options: Options) -> Result<()> {
    let tls = RustlsConfig::from_pem_file(&options.cert, &options.key)
        .await
        .map_err(|_| {
            Error::new(
                "TLS_CONFIG_INVALID",
                "Could not load the PEM certificate and matching private key.",
            )
        })?;
    let router = router(catalog, options.host)?;
    let listener = bind(options.listen)?;
    let local_addr = listener.local_addr()?;
    let server = from_tcp_rustls(listener, tls)?.first_request_timeout(Duration::from_secs(15));
    eprintln!("HTTPS listening on {local_addr}");
    server
        .serve(router.into_make_service())
        .await
        .map_err(server_error)?;
    Ok(())
}

pub async fn serve_local(catalog: Catalog, options: LocalOptions) -> Result<()> {
    if !options.listen.ip().is_loopback() {
        return Err(Error::new(
            "LOOPBACK_REQUIRED",
            "Bind HTTP to a loopback address and use a reverse proxy.",
        ));
    }
    let router = router(catalog, options.host)?;
    let listener = bind(options.listen)?;
    let local_addr = listener.local_addr()?;
    let server = axum_server::from_tcp(listener)?.first_request_timeout(Duration::from_secs(15));
    eprintln!("HTTP listening on {local_addr}");
    server
        .serve(router.into_make_service())
        .await
        .map_err(server_error)?;
    Ok(())
}

fn bind(address: SocketAddr) -> Result<TcpListener> {
    TcpListener::bind(address)
        .map_err(|_| Error::new("HTTP_BIND_FAILED", "Cannot bind the requested address."))
}

fn server_error(_: std::io::Error) -> Error {
    Error::new("HTTP_ERROR", "The HTTP server could not continue.")
}

fn router(catalog: Catalog, hosts: Vec<String>) -> Result<Router> {
    let authorities = hosts
        .iter()
        .map(|host| {
            let invalid = || Error::invalid("Each --host must be a hostname or host:port.");
            if host.len() > 255 || host.contains('@') {
                return Err(invalid());
            }
            Authority::try_from(host.as_str()).map_err(|_| invalid())
        })
        .collect::<Result<Vec<_>>>()?;
    let storage = Storage::initialize(&catalog.storage)?;
    let tokens = Tokens::open(&catalog.storage)?;
    let catalog = Arc::new(catalog);
    let mcp = ContextMcp::new(catalog.clone(), storage);
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .enforce_origin_validation()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(MAX_BODY_BYTES);
    let service = StreamableHttpService::new(
        move || Ok(mcp.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    let auth = Arc::new(Auth {
        tokens,
        slots: Arc::new(Semaphore::new(16)),
        hosts: authorities,
    });
    let agent = Arc::new(AgentState {
        catalog,
        slots: Arc::new(Semaphore::new(8)),
    });
    Ok(Router::new()
        .route(
            "/agent-context",
            post(agent_context).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/personal-memory",
            post(personal_memory).layer(DefaultBodyLimit::max(12 * 1024)),
        )
        .with_state(agent)
        .route_service("/mcp", service)
        .route_layer(middleware::from_fn_with_state(auth, authenticate)))
}

async fn agent_context(
    State(state): State<Arc<AgentState>>,
    Extension(principal): Extension<Principal>,
    input: std::result::Result<
        Json<coordination::Request>,
        axum::extract::rejection::JsonRejection,
    >,
) -> std::result::Result<Json<AgentContext>, StatusCode> {
    let Json(input) = input.map_err(|error| error.status())?;
    state
        .run(move |catalog| coordination::resolve(catalog, input, principal.profile_id.as_deref()))
        .await
}

async fn personal_memory(
    State(state): State<Arc<AgentState>>,
    Extension(principal): Extension<Principal>,
    input: std::result::Result<Json<personal::Request>, axum::extract::rejection::JsonRejection>,
) -> std::result::Result<Json<personal::Reply>, StatusCode> {
    let Json(input) = input.map_err(|error| error.status())?;
    let profile = principal.profile_id.ok_or(StatusCode::FORBIDDEN)?;
    state
        .run(move |catalog| personal::execute(catalog, &profile, input))
        .await
}

async fn authenticate(State(auth): State<Arc<Auth>>, mut request: Request, next: Next) -> Response {
    // Desktop clients have no Origin. Reject browser requests before inspecting credentials.
    if request.headers().contains_key(ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(hash) = bearer_hash(request.headers()) else {
        return unauthorized();
    };
    request.headers_mut().remove(AUTHORIZATION);
    if request.uri().path() != "/mcp" && !allowed_host(&request, &auth.hosts) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = auth.slots.clone().try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let verified = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        auth.tokens.principal(&hash)
    })
    .await;
    let principal = match verified {
        Ok(Ok(Some(principal))) => principal,
        Ok(Ok(None)) => return unauthorized(),
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    request.extensions_mut().insert(principal);

    let mut response = timeout(REQUEST_TIMEOUT, next.run(request))
        .await
        .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response());
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn allowed_host(request: &Request, hosts: &[Authority]) -> bool {
    let mut headers = request.headers().get_all(HOST).iter();
    let authority = match headers.next() {
        Some(value) if headers.next().is_none() => Authority::try_from(value.as_bytes()).ok(),
        Some(_) => None,
        None => request.uri().authority().cloned(),
    };
    authority.is_some_and(|incoming| {
        hosts.iter().any(|allowed| {
            allowed.host().eq_ignore_ascii_case(incoming.host())
                && allowed
                    .port_u16()
                    .is_none_or(|port| Some(port) == incoming.port_u16())
        })
    })
}

fn bearer_hash(headers: &HeaderMap) -> Option<String> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        return None;
    }
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") {
        return hash_if_valid(token.trim_start_matches(' '));
    }
    None
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [
            (
                WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"context-mcp\""),
            ),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
    )
        .into_response()
}
