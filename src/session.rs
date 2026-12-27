use std::error::Error;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use rcgen::{CertifiedKey, generate_simple_self_signed};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use subtle::ConstantTimeEq;

pub const CODE_LEN: usize = 16;
const NAME: &str = "onedesk.local";
const PROTOCOL: &[u8] = b"onedesk/1";

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub struct Identity {
    cert: CertificateDer<'static>,
    config: Arc<ServerConfig>,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let CertifiedKey { cert, key_pair } = generate_simple_self_signed(vec![NAME.to_owned()])?;
        let cert = cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(key_pair.serialize_der());
        let mut config = ServerConfig::builder_with_provider(crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key.into())?;
        config.alpn_protocols.push(PROTOCOL.to_vec());
        Ok(Self {
            cert,
            config: Arc::new(config),
        })
    }

    pub fn certificate(&self) -> &[u8] {
        self.cert.as_ref()
    }

    pub fn authorize(
        &self,
        socket: TcpStream,
        code: &[u8; CODE_LEN],
    ) -> Result<StreamOwned<ServerConnection, TcpStream>> {
        configure(&socket)?;
        let mut socket = socket;
        let mut connection = ServerConnection::new(self.config.clone())?;
        while connection.is_handshaking() {
            connection.complete_io(&mut socket)?;
        }
        if connection.alpn_protocol() != Some(PROTOCOL) {
            return Err(denied().into());
        }
        let mut stream = StreamOwned::new(connection, socket);
        authorize_code(&mut stream, code)?;
        Ok(stream)
    }
}

pub fn connect(
    socket: TcpStream,
    cert: Vec<u8>,
    code: &[u8; CODE_LEN],
) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    configure(&socket)?;
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(cert))?;
    let mut config = ClientConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols.push(PROTOCOL.to_vec());
    let mut socket = socket;
    let mut connection = ClientConnection::new(Arc::new(config), ServerName::try_from(NAME)?)?;
    while connection.is_handshaking() {
        connection.complete_io(&mut socket)?;
    }
    if connection.alpn_protocol() != Some(PROTOCOL) {
        return Err(denied().into());
    }
    let mut stream = StreamOwned::new(connection, socket);
    send_code(&mut stream, code)?;
    Ok(stream)
}

pub(crate) fn authorize_code(
    stream: &mut (impl Read + Write),
    code: &[u8; CODE_LEN],
) -> io::Result<()> {
    let mut supplied = [0; CODE_LEN];
    stream.read_exact(&mut supplied)?;
    let accepted = bool::from(supplied.ct_eq(code));
    stream.write_all(&[u8::from(accepted)])?;
    stream.flush()?;
    if !accepted {
        return Err(denied());
    }
    Ok(())
}

pub(crate) fn send_code(stream: &mut (impl Read + Write), code: &[u8; CODE_LEN]) -> io::Result<()> {
    stream.write_all(code)?;
    stream.flush()?;
    let mut accepted = [0];
    stream.read_exact(&mut accepted)?;
    if accepted != [1] {
        return Err(denied());
    }
    Ok(())
}

#[expect(
    deprecated,
    reason = "The Windows prototype uses ring's conventional TLS 1.3 algorithms"
)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn configure(socket: &TcpStream) -> io::Result<()> {
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))
}

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "Sessão OneDesk recusada")
}
