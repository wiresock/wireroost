// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! One call to the server: a connection of its own, a request, the answer.
//! Nothing runs beside the future of the call, so dropping it closes the
//! connection. That is how a cancelled wait ends on the server too.

use std::fmt;
use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs};

use crate::profile::{Base, Profile};

/// How long the connection itself may take, all addresses of the host together.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// What to ask the server for.
#[derive(Clone)]
pub struct Call {
    pub method: Method,
    /// The path and the query, as they go into the request.
    pub path: String,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub body: Bytes,
    /// How long the whole call may take.
    pub limit: Duration,
    /// The most bytes of an answer that are taken.
    pub max_answer: usize,
}

/// What the server answered, an error included.
#[derive(Debug)]
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Answer {
    /// The value of a header, when it is there as text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

/// Why there is no answer.
#[derive(Debug)]
pub enum Failure {
    /// There was no connection, so the server has seen nothing of the call.
    NotSent(String),
    /// The call may have reached the server.
    NoAnswer(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Failure::NotSent(text) | Failure::NoAnswer(text)) = self;
        f.write_str(text)
    }
}

pub struct Client {
    base: Base,
    headers: Vec<(HeaderName, HeaderValue)>,
    tls: Option<(TlsConnector, ServerName<'static>)>,
}

impl Client {
    pub fn new(profile: &Profile) -> Result<Client, String> {
        let base = profile.base.clone();
        let tls = if base.https {
            let name = ServerName::try_from(base.host.clone())
                .map_err(|_| format!("the host of {base} cannot be in a certificate"))?;
            Some((connector(profile)?, name))
        } else {
            None
        };
        Ok(Client {
            base,
            headers: profile.headers.clone(),
            tls,
        })
    }

    pub async fn call(&self, call: Call) -> Result<Answer, Failure> {
        let limit = call.limit;
        // The time of the connection is part of the whole time.
        let begun = tokio::time::Instant::now();
        let stream = timeout(limit.min(CONNECT_LIMIT), self.connect())
            .await
            .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
            .map_err(|e| {
                Failure::NotSent(format!("server {} is unreachable: {}", self.base, why(&e)))
            })?;
        let exchange = async {
            match &self.tls {
                None => self.exchange(stream, call).await,
                Some((tls, name)) => {
                    let stream = tls.connect(name.clone(), stream).await.map_err(|e| {
                        Failure::NotSent(format!(
                            "the secure connection to {} was not established: {e}",
                            self.base
                        ))
                    })?;
                    self.exchange(stream, call).await
                }
            }
        };
        timeout(limit.saturating_sub(begun.elapsed()), exchange)
            .await
            .unwrap_or_else(|_| {
                Err(Failure::NoAnswer(format!(
                    "server {} did not answer within {} seconds",
                    self.base,
                    limit.as_secs()
                )))
            })
    }

    /// Connects to the first address of the host that answers. The time is
    /// shared between the addresses: one that stays silent, such as an IPv6
    /// address without a route, must not take it all.
    async fn connect(&self) -> io::Result<TcpStream> {
        let addresses: Vec<_> = tokio::net::lookup_host((self.base.host.as_str(), self.base.port))
            .await?
            .collect();
        let share = CONNECT_LIMIT / addresses.len().max(1) as u32;
        let mut last = io::Error::new(io::ErrorKind::NotFound, "the host has no address");
        for address in addresses {
            match timeout(share, TcpStream::connect(address)).await {
                Ok(Ok(stream)) => {
                    stream.set_nodelay(true)?;
                    return Ok(stream);
                }
                Ok(Err(e)) => last = e,
                Err(_) => last = io::ErrorKind::TimedOut.into(),
            }
        }
        Err(last)
    }

    async fn exchange(
        &self,
        stream: impl AsyncRead + AsyncWrite + Unpin,
        call: Call,
    ) -> Result<Answer, Failure> {
        let broke = |e: &dyn fmt::Display| {
            Failure::NoAnswer(format!(
                "the connection to server {} broke before the answer was there: {e}",
                self.base
            ))
        };
        let mut request = Request::builder()
            .method(call.method)
            .uri(format!("{}{}", self.base.prefix, call.path))
            .header(header::HOST, &self.base.authority)
            .header(header::CONNECTION, "close")
            .header(
                header::USER_AGENT,
                concat!("wireroost-mcp/", env!("CARGO_PKG_VERSION")),
            );
        for (name, value) in self.headers.iter().chain(&call.headers) {
            request = request.header(name, value);
        }
        let request = request
            .body(Full::new(call.body))
            .map_err(|e| Failure::NotSent(format!("the request was not sent: {e}")))?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|e| broke(&e))?;
        let answer = async {
            let answer = sender.send_request(request).await.map_err(|e| broke(&e))?;
            let (head, body) = answer.into_parts();
            let body = Limited::new(body, call.max_answer)
                .collect()
                .await
                .map_err(|e| {
                    if e.is::<LengthLimitError>() {
                        Failure::NoAnswer(format!(
                            "the answer of server {} is larger than {} bytes and was not taken",
                            self.base, call.max_answer
                        ))
                    } else {
                        broke(&e)
                    }
                })?
                .to_bytes();
            Ok(Answer {
                status: head.status,
                headers: head.headers,
                body,
            })
        };
        // The connection does its work only while it is polled. When it is done
        // first, what it has read is still there for the answer.
        let (mut connection, mut answer) = (pin!(connection), pin!(answer));
        tokio::select! {
            biased;
            answer = &mut answer => answer,
            _ = &mut connection => answer.await,
        }
    }
}

/// An error of the connection in plain words.
fn why(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::TimedOut => "the connection was not established in time".into(),
        io::ErrorKind::ConnectionRefused => "the connection was refused".into(),
        _ => e.to_string(),
    }
}

/// TLS with the root certificates of `cacert`, or of the system without it.
fn connector(profile: &Profile) -> Result<TlsConnector, String> {
    let mut roots = RootCertStore::empty();
    match &profile.cacert {
        Some(path) => {
            let wrong = |e: &dyn fmt::Display| {
                format!("cannot use the certificates in {}: {e}", path.display())
            };
            for certificate in CertificateDer::pem_file_iter(path).map_err(|e| wrong(&e))? {
                let certificate = certificate.map_err(|e| wrong(&e))?;
                roots.add(certificate).map_err(|e| wrong(&e))?;
            }
            if roots.is_empty() {
                return Err(wrong(&"there is none"));
            }
        }
        None => {
            roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            if roots.is_empty() {
                return Err("this system has no root certificates to check the server with: name a file of them in the profile, cacert = \"PATH\"".into());
            }
        }
    }
    let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}
