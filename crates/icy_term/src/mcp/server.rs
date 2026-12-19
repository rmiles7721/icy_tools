use std::net::IpAddr;
use std::sync::{Arc, OnceLock};

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::mcp::handlers::IcyTermMcpHandler;
use crate::mcp::McpCommand;

/// Where the MCP server listens and the password (token) it asks for.
///
/// Default: 127.0.0.1 with no token (only programs on this computer can connect).
/// `--mcp-host 0.0.0.0` (or a LAN address) lets other computers connect - then a token is
/// required: `--mcp-token <secret>` or the `ICY_TERM_MCP_TOKEN` environment variable.
/// Clients send it as `Authorization: Bearer <token>` (or `?token=<token>` on the URL).
#[derive(Debug, Clone)]
pub struct McpListen {
    pub host: String,
    pub token: Option<String>,
}

static LISTEN: OnceLock<McpListen> = OnceLock::new();

pub fn set_mcp_listen(host: Option<String>, token: Option<String>) {
    let token = token
        .or_else(|| std::env::var("ICY_TERM_MCP_TOKEN").ok())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let _ = LISTEN.set(McpListen {
        host: host.filter(|h| !h.trim().is_empty()).unwrap_or_else(|| "127.0.0.1".to_string()),
        token,
    });
}

#[must_use]
pub fn mcp_listen() -> McpListen {
    LISTEN.get().cloned().unwrap_or(McpListen {
        host: "127.0.0.1".to_string(),
        token: std::env::var("ICY_TERM_MCP_TOKEN").ok().filter(|t| !t.trim().is_empty()),
    })
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Binds the MCP listener as configured.  Refuses to listen on the network without a token.
pub async fn bind_mcp_listener(port: u16) -> std::io::Result<TcpListener> {
    let listen = mcp_listen();
    if !is_loopback(&listen.host) && listen.token.is_none() {
        return Err(std::io::Error::other(
            "MCP on the network needs a token: add --mcp-token <secret> (or set ICY_TERM_MCP_TOKEN)",
        ));
    }
    TcpListener::bind((listen.host.as_str(), port)).await
}

fn token_ok(request: &Request, token: &str) -> bool {
    let header = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::trim);
    let query = request.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
    let given = header.or(query).unwrap_or("");
    // constant-time compare
    given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

async fn require_token(request: Request, next: Next) -> Response {
    if let Some(token) = mcp_listen().token {
        if !token_ok(&request, &token) {
            return (StatusCode::UNAUTHORIZED, "IcyTerm MCP: missing or wrong token").into_response();
        }
    }
    next.run(request).await
}

pub struct McpServer {
    pub handler: IcyTermMcpHandler,
}

impl McpServer {
    #[must_use]
    pub fn new() -> (Self, mpsc::UnboundedReceiver<McpCommand>) {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let handler = IcyTermMcpHandler::new(command_tx);
        (Self { handler }, command_rx)
    }

    pub async fn start(self: Arc<Self>, port: u16) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let listener = bind_mcp_listener(port).await?;
        self.serve(listener).await
    }

    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let session_manager = Arc::new(LocalSessionManager::default());
        let config = StreamableHttpServerConfig::default();

        // rmcp's StreamableHttpService expects a factory that can create a fresh service per session.
        let handler = self.handler.clone();
        let mcp_service = StreamableHttpService::new(move || Ok(handler.clone()), session_manager, config);

        let app = Router::new().route_service("/", mcp_service).layer(middleware::from_fn(require_token));

        log::info!(
            "MCP Streamable HTTP server listening on {}{}",
            listener.local_addr()?,
            if mcp_listen().token.is_some() { " (token required)" } else { "" }
        );

        axum::serve(listener, app).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection() {
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("localhost"));
        assert!(is_loopback("::1"));
        assert!(!is_loopback("0.0.0.0"));
        assert!(!is_loopback("192.168.86.35"));
    }

    #[test]
    fn token_check() {
        let req = Request::builder()
            .uri("/")
            .header("Authorization", "Bearer abc123")
            .body(axum::body::Body::empty())
            .unwrap();
        assert!(token_ok(&req, "abc123"));
        assert!(!token_ok(&req, "abc124"));
        let req = Request::builder().uri("/?token=abc123").body(axum::body::Body::empty()).unwrap();
        assert!(token_ok(&req, "abc123"));
        let req = Request::builder().uri("/").body(axum::body::Body::empty()).unwrap();
        assert!(!token_ok(&req, "abc123"));
    }
}
