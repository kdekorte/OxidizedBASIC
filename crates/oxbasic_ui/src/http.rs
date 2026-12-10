//! Dedicated asynchronous HTTPS worker for nonvisual `HttpRequest` components.

use reqwest::{
    header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT},
    redirect::Policy,
    Client, Method,
};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
static NEXT_REQUEST_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn next_request_id() -> u64 {
    NEXT_REQUEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug)]
pub struct HttpRequest {
    pub id: u64,
    pub form: usize,
    pub control: usize,
    pub generation: u64,
    pub url: String,
    pub method: String,
    pub body: String,
    pub headers: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResult {
    pub id: u64,
    pub form: usize,
    pub control: usize,
    pub generation: u64,
    pub status: Option<u16>,
    pub response_text: String,
    pub error: Option<String>,
}

enum WorkerCommand {
    Start(HttpRequest),
    Cancel(u64),
}

#[derive(Clone)]
pub struct HttpClient {
    tx: tokio::sync::mpsc::UnboundedSender<WorkerCommand>,
}

impl HttpClient {
    pub fn start() -> (Self, Receiver<HttpResult>) {
        let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
        let (result_tx, result_rx) = mpsc::channel();
        thread::Builder::new()
            .name("oxbasic-http".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build HTTPS runtime");
                runtime.block_on(worker(command_rx, result_tx));
            })
            .expect("start HTTPS worker");
        (Self { tx: command_tx }, result_rx)
    }

    pub fn send(&self, request: HttpRequest) -> Result<(), HttpRequest> {
        self.tx
            .send(WorkerCommand::Start(request))
            .map_err(|error| match error.0 {
                WorkerCommand::Start(request) => request,
                WorkerCommand::Cancel(_) => unreachable!(),
            })
    }

    pub fn cancel(&self, id: u64) {
        let _ = self.tx.send(WorkerCommand::Cancel(id));
    }
}

async fn worker(
    mut commands: tokio::sync::mpsc::UnboundedReceiver<WorkerCommand>,
    results: Sender<HttpResult>,
) {
    let client = match Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many redirects");
            }
            if attempt.url().scheme() != "https" {
                return attempt.error("refusing redirect from HTTPS to non-HTTPS URL");
            }
            attempt.follow()
        }))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            while let Some(command) = commands.recv().await {
                if let WorkerCommand::Start(request) = command {
                    let _ = results.send(failed_result(
                        request,
                        format!("could not initialize HTTPS client: {error}"),
                    ));
                }
            }
            return;
        }
    };

    let mut tasks = HashMap::new();
    while let Some(command) = commands.recv().await {
        match command {
            WorkerCommand::Start(request) => {
                let client = client.clone();
                let results = results.clone();
                let id = request.id;
                tasks.insert(
                    id,
                    tokio::spawn(async move {
                        let result = match execute(&client, &request).await {
                            Ok((status, response_text)) => HttpResult {
                                id: request.id,
                                form: request.form,
                                control: request.control,
                                generation: request.generation,
                                status: Some(status),
                                response_text,
                                error: None,
                            },
                            Err(error) => failed_result(request, error),
                        };
                        let _ = results.send(result);
                    }),
                );
            }
            WorkerCommand::Cancel(id) => {
                if let Some(task) = tasks.remove(&id) {
                    task.abort();
                }
            }
        }
        tasks.retain(|_, task| !task.is_finished());
    }
}

fn failed_result(request: HttpRequest, error: String) -> HttpResult {
    HttpResult {
        id: request.id,
        form: request.form,
        control: request.control,
        generation: request.generation,
        status: None,
        response_text: String::new(),
        error: Some(error),
    }
}

async fn execute(client: &Client, request: &HttpRequest) -> Result<(u16, String), String> {
    let url = reqwest::Url::parse(&request.url).map_err(|error| format!("invalid URL: {error}"))?;
    if url.scheme() != "https" {
        return Err("only HTTPS URLs are supported".into());
    }
    let method = match request.method.to_ascii_uppercase().as_str() {
        "GET" => Method::GET,
        "POST" => Method::POST,
        other => return Err(format!("unsupported HTTP method: {other}")),
    };
    let mut builder = client.request(method.clone(), url);
    let headers = parse_headers(&request.headers)?;
    let has_content_type = headers.contains_key(reqwest::header::CONTENT_TYPE);
    builder = builder.headers(headers);
    if method == Method::POST {
        if !has_content_type {
            builder = builder.header(reqwest::header::CONTENT_TYPE, "text/plain; charset=utf-8");
        }
        builder = builder.body(request.body.clone());
    }
    let mut response = builder.send().await.map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if response
        .content_length()
        .is_some_and(|length| length > RESPONSE_LIMIT as u64)
    {
        return Err(format!(
            "response exceeds the {} byte limit",
            RESPONSE_LIMIT
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len().saturating_add(chunk.len()) > RESPONSE_LIMIT {
            return Err(format!(
                "response exceeds the {} byte limit",
                RESPONSE_LIMIT
            ));
        }
        body.extend_from_slice(&chunk);
    }
    String::from_utf8(body)
        .map(|text| (status, text))
        .map_err(|_| "response body is not valid UTF-8".into())
}

fn parse_headers(headers: &str) -> Result<HeaderMap, String> {
    let mut parsed = HeaderMap::new();
    parsed.insert(
        USER_AGENT,
        HeaderValue::from_static(concat!("OxidizedBASIC/", env!("CARGO_PKG_VERSION"))),
    );

    for (index, line) in headers.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':').ok_or_else(|| {
            format!(
                "invalid HTTP header on line {}: expected Name: Value",
                index + 1
            )
        })?;
        let name = HeaderName::from_bytes(name.trim().as_bytes())
            .map_err(|error| format!("invalid HTTP header name on line {}: {error}", index + 1))?;
        let value = HeaderValue::from_str(value.trim())
            .map_err(|error| format!("invalid HTTP header value on line {}: {error}", index + 1))?;
        if name == USER_AGENT {
            parsed.insert(USER_AGENT, value);
        } else {
            parsed.append(name, value);
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader as AsyncBufReader};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    fn request(url: &str, method: &str) -> HttpRequest {
        HttpRequest {
            id: 1,
            form: 0,
            control: 0,
            generation: 1,
            url: url.into(),
            method: method.into(),
            body: String::new(),
            headers: String::new(),
        }
    }

    fn local_https_server(
        expected_requests: usize,
        handler: impl Fn(String, Vec<u8>, Vec<(String, String)>) -> (u16, String)
            + Send
            + Sync
            + 'static,
    ) -> String {
        let cert_file = std::fs::File::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/certs/localhost.pem"
        ))
        .unwrap();
        let certs: Vec<CertificateDer<'static>> =
            rustls_pemfile::certs(&mut std::io::BufReader::new(cert_file))
                .collect::<Result<_, _>>()
                .unwrap();
        let key_file = std::fs::File::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/certs/localhost.key"
        ))
        .unwrap();
        let key: PrivateKeyDer<'static> =
            rustls_pemfile::private_key(&mut std::io::BufReader::new(key_file))
                .unwrap()
                .unwrap();
        let tls = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(tls));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = TcpListener::from_std(listener).unwrap();
                for _ in 0..expected_requests {
                    let (stream, _) = listener.accept().await.unwrap();
                    let stream = acceptor.accept(stream).await.unwrap();
                    let mut reader = AsyncBufReader::new(stream);
                    let mut request_line = String::new();
                    reader.read_line(&mut request_line).await.unwrap();
                    let mut content_length = 0usize;
                    let mut headers = Vec::new();
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).await.unwrap();
                        if line == "\r\n" || line.is_empty() {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':') {
                            let name = name.trim().to_ascii_lowercase();
                            let value = value.trim().to_string();
                            if name == "content-length" {
                                content_length = value.parse::<usize>().unwrap_or(0);
                            }
                            headers.push((name, value));
                        }
                    }
                    let mut body = vec![0; content_length];
                    reader.read_exact(&mut body).await.unwrap();
                    let (status, body) =
                        handler(request_line.trim().to_string(), body, headers);
                    let reason = match status {
                        201 => "Created",
                        404 => "Not Found",
                        _ => "OK",
                    };
                    let response = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let mut stream = reader.into_inner();
                    stream.write_all(response.as_bytes()).await.unwrap();
                    stream.shutdown().await.unwrap();
                }
            });
        });
        format!("https://localhost:{}", address.port())
    }

    fn client_with_test_ca() -> Client {
        let pem =
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/certs/ca.pem")).unwrap();
        let certificate = reqwest::Certificate::from_pem(&pem).unwrap();
        Client::builder()
            .add_root_certificate(certificate)
            .timeout(Duration::from_secs(3))
            .redirect(Policy::none())
            .build()
            .unwrap()
    }

    #[test]
    fn rejects_non_https_before_connecting() {
        let client = Client::new();
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(execute(&client, &request("http://127.0.0.1/", "GET")))
            .unwrap_err();
        assert_eq!(error, "only HTTPS URLs are supported");
    }

    #[test]
    fn only_get_and_post_are_accepted() {
        let client = Client::new();
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(execute(&client, &request("https://example.com/", "DELETE")))
            .unwrap_err();
        assert!(error.contains("unsupported HTTP method"));
    }

    #[test]
    fn local_https_get_and_post_return_status_and_utf8_body() {
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
        let url = local_https_server(2, |request, body, _headers| {
            if request.starts_with("GET ") {
                assert!(body.is_empty());
                (200, "got ✓".to_string())
            } else {
                assert!(request.starts_with("POST "));
                assert_eq!(body, b"payload");
                (201, "posted".to_string())
            }
        });
        let client = client_with_test_ca();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let get = runtime
            .block_on(execute(&client, &request(&url, "GET")))
            .unwrap();
        assert_eq!(get, (200, "got ✓".to_string()));
        let mut post = request(&url, "POST");
        post.body = "payload".into();
        let posted = runtime.block_on(execute(&client, &post)).unwrap();
        assert_eq!(posted, (201, "posted".to_string()));
    }

    #[test]
    fn worker_reports_http_error_status_as_a_response_not_a_transport_error() {
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
        let url = local_https_server(1, |_, _, _| (404, "missing".to_string()));
        let client = client_with_test_ca();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime
            .block_on(execute(&client, &request(&url, "GET")))
            .unwrap();
        assert_eq!(result, (404, "missing".to_string()));
    }

    #[test]
    fn sends_default_user_agent_and_custom_headers_with_user_agent_override() {
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
        let url = local_https_server(2, |_, _, headers| {
            let user_agent = headers
                .iter()
                .find(|(name, _)| name == "user-agent")
                .map(|(_, value)| value.as_str())
                .unwrap();
            let custom = headers
                .iter()
                .find(|(name, _)| name == "x-test")
                .map(|(_, value)| value.as_str());
            let content_type = headers
                .iter()
                .find(|(name, _)| name == "content-type")
                .map(|(_, value)| value.as_str());
            (200, format!("{user_agent}|{custom:?}|{content_type:?}"))
        });
        let client = client_with_test_ca();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let default = runtime
            .block_on(execute(&client, &request(&url, "GET")))
            .unwrap();
        assert_eq!(
            default.1,
            format!("OxidizedBASIC/{}|None|None", env!("CARGO_PKG_VERSION"))
        );

        let mut custom = request(&url, "POST");
        custom.body = "payload".into();
        custom.headers =
            "x-test: hello\nuser-agent: MyClient/1.0\ncontent-type: application/json".into();
        let overridden = runtime.block_on(execute(&client, &custom)).unwrap();
        assert_eq!(
            overridden.1,
            "MyClient/1.0|Some(\"hello\")|Some(\"application/json\")"
        );
    }

    #[test]
    fn rejects_malformed_custom_header_lines() {
        let error = parse_headers("not a header").unwrap_err();
        assert!(error.contains("line 1"));
        assert!(parse_headers("Bad Name: value").is_err());
    }
}
