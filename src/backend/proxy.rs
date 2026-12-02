// SPDX-License-Identifier: GPL-3.0-only
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{self, ClientConfig, RootCertStore, pki_types::ServerName},
};
use zeroize::Zeroizing;

use crate::settings::{ProxyConfig, ProxyKind};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(12);

pub(super) struct TransportProxy {
    url: Option<Zeroizing<String>>,
    mode: &'static str,
    task: Option<JoinHandle<()>>,
}

impl TransportProxy {
    pub(super) async fn prepare(config: Option<ProxyConfig>) -> Result<Self> {
        let Some(config) = config else {
            return Ok(Self {
                url: None,
                mode: "Прямое соединение",
                task: None,
            });
        };
        let mode = config.kind.label();
        if config.kind == ProxyKind::Socks5 {
            return Ok(Self {
                url: Some(config.endpoint()?),
                mode,
                task: None,
            });
        }
        config.endpoint()?;
        let address = config.address()?;
        let tls = if config.kind == ProxyKind::Https {
            let host = config
                .host
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']');
            let name = ServerName::try_from(host.to_owned())
                .map_err(|_| anyhow::anyhow!("Неверное имя TLS-сервера прокси."))?;
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            Some((name, tls_connector(roots)?))
        } else {
            None
        };
        let authorization = if config.username.is_empty() {
            None
        } else {
            let credentials = Zeroizing::new(format!("{}:{}", config.username, *config.password));
            Some(Zeroizing::new(
                general_purpose::STANDARD.encode(credentials.as_bytes()),
            ))
        };
        let mut random = Zeroizing::new([0_u8; 32]);
        getrandom::fill(&mut *random)
            .map_err(|_| anyhow::anyhow!("Нет источника случайных чисел."))?;
        let token = Zeroizing::new(general_purpose::URL_SAFE_NO_PAD.encode(random.as_slice()));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .context("Не удалось запустить локальный адаптер HTTP.")?;
        let local = listener.local_addr()?;
        let url = Zeroizing::new(format!("socks5://rustgram:{}@{local}", *token));
        let state = Arc::new(HttpProxy {
            address,
            authorization,
            token,
            tls,
        });
        let task = tokio::spawn(serve(listener, state));
        Ok(Self {
            url: Some(url),
            mode,
            task: Some(task),
        })
    }

    pub(super) fn url(&self) -> Option<String> {
        self.url.as_ref().map(|url| url.as_str().to_owned())
    }

    pub(super) fn label(&self) -> &'static str {
        self.mode
    }
}

impl Drop for TransportProxy {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

struct HttpProxy {
    address: String,
    authorization: Option<Zeroizing<String>>,
    token: Zeroizing<String>,
    tls: Option<(ServerName<'static>, TlsConnector)>,
}

fn tls_connector(roots: RootCertStore) -> Result<TlsConnector> {
    let config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

trait Tunnel: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Tunnel for T {}

async fn serve(listener: TcpListener, state: Arc<HttpProxy>) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept(), if connections.len() < 16 => {
                let Ok((socket, _)) = accepted else { break; };
                let state = Arc::clone(&state);
                connections.spawn(async move {
                    let _ = relay(socket, &state).await;
                });
            }
        }
    }
}

async fn relay(mut downstream: TcpStream, state: &HttpProxy) -> Result<()> {
    let target = timeout(
        HANDSHAKE_TIMEOUT,
        socks_target(&mut downstream, &state.token),
    )
    .await??;
    let upstream = timeout(HANDSHAKE_TIMEOUT, connect_http(state, target)).await;
    let mut upstream = match upstream {
        Ok(Ok(stream)) => stream,
        _ => {
            downstream
                .write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0])
                .await?;
            bail!("HTTP-прокси не открыл туннель.");
        }
    };
    downstream
        .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
        .await?;
    tokio::io::copy_bidirectional(&mut downstream, &mut upstream).await?;
    Ok(())
}

async fn socks_target(socket: &mut TcpStream, token: &str) -> Result<SocketAddr> {
    let mut greeting = [0; 2];
    socket.read_exact(&mut greeting).await?;
    if greeting[0] != 5 || greeting[1] == 0 {
        bail!("Неверное рукопожатие SOCKS5.");
    }
    let mut methods = vec![0; usize::from(greeting[1])];
    socket.read_exact(&mut methods).await?;
    if !methods.contains(&2) {
        socket.write_all(&[5, 255]).await?;
        bail!("Требуется локальная авторизация.");
    }
    socket.write_all(&[5, 2]).await?;
    if socket.read_u8().await? != 1 {
        bail!("Неверная локальная авторизация.");
    }
    let username_size = socket.read_u8().await?;
    let mut username = vec![0; usize::from(username_size)];
    socket.read_exact(&mut username).await?;
    let password_size = socket.read_u8().await?;
    let mut password = Zeroizing::new(vec![0; usize::from(password_size)]);
    socket.read_exact(&mut password).await?;
    // The local credential is generated for this connection pool, never persisted.
    if username != b"rustgram" || password.as_slice() != token.as_bytes() {
        socket.write_all(&[1, 1]).await?;
        bail!("Неверная локальная авторизация.");
    }
    socket.write_all(&[1, 0]).await?;
    let mut request = [0; 4];
    socket.read_exact(&mut request).await?;
    if request[..3] != [5, 1, 0] {
        bail!("Разрешён только SOCKS5 CONNECT.");
    }
    let ip = match request[3] {
        1 => {
            let mut octets = [0; 4];
            socket.read_exact(&mut octets).await?;
            IpAddr::V4(Ipv4Addr::from(octets))
        }
        4 => {
            let mut octets = [0; 16];
            socket.read_exact(&mut octets).await?;
            IpAddr::V6(Ipv6Addr::from(octets))
        }
        _ => bail!("Допустим только числовой адрес DC Telegram."),
    };
    let port = socket.read_u16().await?;
    if port == 0 {
        bail!("Неверный порт DC Telegram.");
    }
    Ok(SocketAddr::new(ip, port))
}

async fn connect_http(state: &HttpProxy, target: SocketAddr) -> Result<Box<dyn Tunnel>> {
    // Only the configured proxy is contacted; TLS failures never downgrade.
    let socket = TcpStream::connect(&state.address).await?;
    let mut socket: Box<dyn Tunnel> = match &state.tls {
        Some((name, connector)) => Box::new(
            connector
                .connect(name.clone(), socket)
                .await
                .context("TLS-сертификат HTTPS-прокси не подтверждён или соединение прервано.")?,
        ),
        None => Box::new(socket),
    };
    let mut header = Zeroizing::new(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n"));
    if let Some(auth) = &state.authorization {
        header.push_str("Proxy-Authorization: Basic ");
        header.push_str(auth);
        header.push_str("\r\n");
    }
    header.push_str("\r\n");
    socket.write_all(header.as_bytes()).await?;
    let mut response = Vec::new();
    // Read exactly the HTTP header, retaining any following MTProto bytes in the socket.
    while !response.ends_with(b"\r\n\r\n") {
        if response.len() >= 8192 {
            bail!("Ответ HTTP-прокси слишком большой.");
        }
        response.push(socket.read_u8().await?);
    }
    let status = response
        .split(|byte| *byte == b'\n')
        .next()
        .and_then(|line| std::str::from_utf8(line).ok())
        .context("Неверный ответ HTTP-прокси.")?;
    let mut fields = status.split_whitespace();
    let version = fields.next();
    let code = fields.next().and_then(|code| code.parse::<u16>().ok());
    if !matches!(version, Some("HTTP/1.0" | "HTTP/1.1"))
        || !code.is_some_and(|code| (200..300).contains(&code))
    {
        bail!("HTTP-прокси отклонил CONNECT.");
    }
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read_header(socket: &mut (impl AsyncRead + Unpin)) -> Vec<u8> {
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(socket.read_u8().await.unwrap());
        }
        bytes
    }

    #[tokio::test]
    async fn http_connect_relays_only_via_proxy() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let header = read_header(&mut socket).await;
            let header = std::str::from_utf8(&header).unwrap();
            assert!(header.starts_with("CONNECT 192.0.2.1:443 HTTP/1.1\r\n"));
            assert!(header.contains("Proxy-Authorization: Basic dTpw\r\n"));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\n\r\nhello")
                .await
                .unwrap();
            let mut data = [0; 4];
            socket.read_exact(&mut data).await.unwrap();
            assert_eq!(&data, b"ping");
            socket.write_all(b"pong").await.unwrap();
        });
        let state = HttpProxy {
            address: address.to_string(),
            authorization: Some(Zeroizing::new("dTpw".into())),
            token: Zeroizing::new("token".into()),
            tls: None,
        };
        let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = local.local_addr().unwrap();
        let bridge = tokio::spawn(async move {
            let (socket, _) = local.accept().await.unwrap();
            relay(socket, &state).await.unwrap();
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client.write_all(&[5, 1, 2]).await.unwrap();
        let mut reply = [0; 2];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply, [5, 2]);
        client
            .write_all(b"\x01\x08rustgram\x05token")
            .await
            .unwrap();
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply, [1, 0]);
        client
            .write_all(&[5, 1, 0, 1, 192, 0, 2, 1, 1, 187])
            .await
            .unwrap();
        let mut result = [0; 10];
        client.read_exact(&mut result).await.unwrap();
        assert_eq!(result[1], 0);
        let mut hello = [0; 5];
        client.read_exact(&mut hello).await.unwrap();
        assert_eq!(&hello, b"hello");
        client.write_all(b"ping").await.unwrap();
        let mut pong = [0; 4];
        client.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"pong");
        drop(client);
        timeout(Duration::from_secs(2), bridge)
            .await
            .unwrap()
            .unwrap();
        server.await.unwrap();
    }

    // Public test fixtures, not used or trusted by the production client.
    const TEST_CA: &str = "MIIBVTCB/aADAgECAgEBMAoGCCqGSM49BAMCMCAxHjAcBgNVBAMMFVJ1c3RHcmFtIHRlc3Qtb25seSBDQTAgFw0yMDAxMDEwMDAwMDBaGA8yMDk5MDEwMTAwMDAwMFowIDEeMBwGA1UEAwwVUnVzdEdyYW0gdGVzdC1vbmx5IENBMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEdRzKiWzbdtvH7sX05Xs+Dg9FpvqFbOpUfizbQzckbm6zzEpDupXbgeLwXonq0EvLiPIEVwczWcDDhfv/sanrH6MmMCQwEgYDVR0TAQH/BAgwBgEB/wIBADAOBgNVHQ8BAf8EBAMCAQYwCgYIKoZIzj0EAwIDRwAwRAIgRNrNELbLP2XNnjiOvtrSWYA3dWncHlIwC6hR3qYN50YCICuPPcPJHRfNOTktvggDvomy/kpdaLlNUNhv+oiXUqkB";
    const TEST_CERT: &str = "MIIBcDCCARagAwIBAgIBAjAKBggqhkjOPQQDAjAgMR4wHAYDVQQDDBVSdXN0R3JhbSB0ZXN0LW9ubHkgQ0EwIBcNMjAwMTAxMDAwMDAwWhgPMjA5OTAxMDEwMDAwMDBaMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABJsCTuaoNsN3/O03NK2AyA/CIB7Eg2Ax1MJinmPwEV4w8+RZyAI3jGklEbTQRgqaBvV94eUL/OqI6wVqAopSDxOjSzBJMAwGA1UdEwEB/wQCMAAwFAYDVR0RBA0wC4IJbG9jYWxob3N0MBMGA1UdJQQMMAoGCCsGAQUFBwMBMA4GA1UdDwEB/wQEAwIHgDAKBggqhkjOPQQDAgNIADBFAiAEVNQi/12/yDReoVtJhqtHf4CEXMLxOl457nWIkgHsWQIhAPgjYEy2wVk1o3qoHNlOmCqppGxN4H7gNezBzcrBDk1I";
    const TEST_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgcp+KS1iGacb339UYnt+p1k6sPJIxRb3rOieNRMM17h2hRANCAASbAk7mqDbDd/ztNzStgMgPwiAexINgMdTCYp5j8BFeMPPkWcgCN4xpJRG00EYKmgb1feHlC/zqiOsFagKKUg8T";

    #[tokio::test]
    async fn https_connect_validates_certificate_and_never_downgrades() {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let decode = |value: &str| general_purpose::STANDARD.decode(value).unwrap();
        let server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(decode(TEST_CERT))],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(decode(TEST_KEY))),
        )
        .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for accepted in [true, false, false] {
                let (socket, _) = listener.accept().await.unwrap();
                let result = timeout(Duration::from_secs(5), acceptor.accept(socket))
                    .await
                    .unwrap();
                if accepted {
                    let mut socket = result.unwrap();
                    let header = read_header(&mut socket).await;
                    assert!(header.starts_with(b"CONNECT 192.0.2.1:443 HTTP/1.1\r\n"));
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\n\r\nhello")
                        .await
                        .unwrap();
                    socket.shutdown().await.unwrap();
                } else {
                    assert!(result.is_err());
                }
            }
        });
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(decode(TEST_CA))).unwrap();
        let connector = tls_connector(roots).unwrap();
        let mut state = HttpProxy {
            address: address.to_string(),
            authorization: Some(Zeroizing::new("dTpw".into())),
            token: Zeroizing::new("token".into()),
            tls: Some((
                ServerName::try_from("localhost").unwrap(),
                connector.clone(),
            )),
        };
        let target = "192.0.2.1:443".parse().unwrap();
        let mut tunnel = timeout(Duration::from_secs(5), connect_http(&state, target))
            .await
            .unwrap()
            .unwrap();
        let mut hello = [0; 5];
        tunnel.read_exact(&mut hello).await.unwrap();
        assert_eq!(&hello, b"hello");
        drop(tunnel);
        state.tls = Some((ServerName::try_from("wrong.example").unwrap(), connector));
        assert!(
            timeout(Duration::from_secs(5), connect_http(&state, target))
                .await
                .unwrap()
                .is_err()
        );
        state.tls = Some((
            ServerName::try_from("localhost").unwrap(),
            tls_connector(RootCertStore::empty()).unwrap(),
        ));
        assert!(
            timeout(Duration::from_secs(5), connect_http(&state, target))
                .await
                .unwrap()
                .is_err()
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn denied_http_tunnel_is_an_error() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_header(&mut socket).await;
            socket
                .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                .await
                .unwrap();
        });
        let state = HttpProxy {
            address: address.to_string(),
            authorization: None,
            token: Zeroizing::new("token".into()),
            tls: None,
        };
        let target = "192.0.2.1:443".parse().unwrap();
        assert!(connect_http(&state, target).await.is_err());
        server.await.unwrap();
    }
}
