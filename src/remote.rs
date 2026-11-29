use std::{net::IpAddr, time::Duration};

use reqwest::{StatusCode, Url, redirect::Policy};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    error::{Error, Result},
    tokens::hash_if_valid,
};

const MAX_RESPONSE_BYTES: usize = 64 * 1024;

pub async fn post<T: DeserializeOwned>(route: &str, request: &impl Serialize) -> Result<T> {
    let endpoint = std::env::var("CONTEXT_MCP_URL")
        .map_err(|_| Error::invalid("Set CONTEXT_MCP_URL for the client process."))?;
    let token = std::env::var("CONTEXT_MCP_TOKEN")
        .map_err(|_| Error::invalid("Set CONTEXT_MCP_TOKEN for the client process."))?;
    if hash_if_valid(&token).is_none() {
        return Err(Error::invalid(
            "CONTEXT_MCP_TOKEN must contain an issued device token.",
        ));
    }
    let url = endpoint_url(&endpoint, route)?;
    let builder = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(4));
    let client = if url.scheme() == "http" {
        builder.no_proxy()
    } else {
        builder
    }
    .build()
    .map_err(|_| unavailable())?;
    let mut response = client
        .post(url)
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| unavailable())?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED => {
            return Err(Error::new(
                "CONTEXT_UNAUTHORIZED",
                "The device token is missing, invalid or revoked.",
            ));
        }
        StatusCode::FORBIDDEN if route == "personal-memory" => {
            return Err(Error::new(
                "PROFILE_REQUIRED",
                "Use a device token linked to a personal profile and check the server host configuration.",
            ));
        }
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
            if route == "personal-memory" =>
        {
            return Err(Error::invalid(
                "The server rejected the memory entry or request.",
            ));
        }
        StatusCode::NOT_FOUND => {
            return Err(Error::new(
                "CONTEXT_NOT_FOUND",
                "Verify the server version, proxy routes and the requested project or profile.",
            ));
        }
        _ => return Err(unavailable()),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_RESPONSE_BYTES - bytes.len() {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| unavailable())
}

fn unavailable() -> Error {
    Error::new(
        "CONTEXT_UNAVAILABLE",
        "Unable to contact or read context from the server. Verify the endpoint and catalog.",
    )
}

fn endpoint_url(value: &str, route: &str) -> Result<Url> {
    let invalid = || {
        Error::invalid(
            "CONTEXT_MCP_URL must be an HTTPS URL ending in /mcp, or an HTTP loopback URL for local use.",
        )
    };
    let url = Url::parse(value).map_err(|_| invalid())?;
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.path().ends_with("/mcp")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    url.join(route).map_err(|_| invalid())
}
