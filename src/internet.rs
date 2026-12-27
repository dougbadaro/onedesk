use std::io::{self, Read, Write};
use std::str::FromStr;
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, RelayMode, RelayUrl, Watcher};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::{Handle, Runtime};
use tokio::time::timeout;

use crate::session::{self, CODE_LEN, Result};

const ALPN: &[u8] = b"onedesk/internet/1";
const INVITE_PREFIX: &str = "onedesk1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const IO_TIMEOUT: Duration = Duration::from_secs(12);

pub struct Invitation {
    address: EndpointAddr,
    code: [u8; CODE_LEN],
}

impl FromStr for Invitation {
    type Err = io::Error;

    fn from_str(input: &str) -> io::Result<Self> {
        let bad = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Convite OneDesk inválido; cole a linha inteira",
            )
        };
        if input.len() > 512 {
            return Err(bad());
        }
        let mut fields = input.trim().split('|');
        if fields.next() != Some(INVITE_PREFIX) {
            return Err(bad());
        }
        let id = fields.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let relay: RelayUrl = fields.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        if RelayMode::Default.relay_map().get(&relay).is_none() {
            return Err(bad());
        }
        let secret = fields.next().ok_or_else(bad)?;
        if fields.next().is_some()
            || secret.len() != CODE_LEN * 2
            || !secret.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(bad());
        }
        let mut code = [0; CODE_LEN];
        for (index, byte) in code.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&secret[index * 2..index * 2 + 2], 16).map_err(|_| bad())?;
        }
        Ok(Self {
            address: EndpointAddr::new(id).with_relay_url(relay),
            code,
        })
    }
}

pub struct Internet {
    endpoint: Endpoint,
    runtime: Runtime,
}

impl Internet {
    pub fn bind(relay_only: bool) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let mut builder = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Default)
            .alpns(vec![ALPN.to_vec()]);
        if relay_only {
            builder = builder.clear_ip_transports();
        }
        let endpoint = runtime.block_on(builder.bind())?;
        Ok(Self { endpoint, runtime })
    }

    pub fn invite(&self, code: &[u8; CODE_LEN]) -> Result<String> {
        self.runtime
            .block_on(async { timeout(CONNECT_TIMEOUT, self.endpoint.online()).await })
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Relay indisponível. Confira a internet e tente novamente.",
                )
            })?;
        let statuses = self.endpoint.home_relay_status().get();
        let relay = statuses
            .iter()
            .find(|status| status.is_connected())
            .map(|status| status.url())
            .ok_or_else(|| io::Error::other("O relay não forneceu um endereço"))?;
        let secret: String = code.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(format!(
            "{INVITE_PREFIX}|{}|{relay}|{secret}",
            self.endpoint.id()
        ))
    }

    pub fn accept(&self, code: &[u8; CODE_LEN]) -> Result<InternetStream> {
        loop {
            let incoming = self
                .runtime
                .block_on(self.endpoint.accept())
                .ok_or_else(|| io::Error::other("O transmissor foi encerrado"))?;
            let connection = match self
                .runtime
                .block_on(async { timeout(IO_TIMEOUT, incoming).await })
            {
                Ok(Ok(connection)) => connection,
                _ => continue,
            };
            let streams = self
                .runtime
                .block_on(async { timeout(IO_TIMEOUT, connection.accept_bi()).await });
            let Ok(Ok((send, recv))) = streams else {
                connection.close(0u32.into(), b"timeout");
                continue;
            };
            let mut stream = InternetStream {
                send,
                recv,
                connection,
                runtime: self.runtime.handle().clone(),
            };
            if session::authorize_code(&mut stream, code).is_ok() {
                return Ok(stream);
            }
        }
    }

    pub fn connect(&self, invite: &Invitation) -> Result<InternetStream> {
        let connection = self
            .runtime
            .block_on(async {
                timeout(
                    CONNECT_TIMEOUT,
                    self.endpoint.connect(invite.address.clone(), ALPN),
                )
                .await
            })
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O transmissor não respondeu; confira se o convite ainda está ativo",
                )
            })??;
        let (send, recv) = self
            .runtime
            .block_on(async { timeout(IO_TIMEOUT, connection.open_bi()).await })??;
        let mut stream = InternetStream {
            send,
            recv,
            connection,
            runtime: self.runtime.handle().clone(),
        };
        session::send_code(&mut stream, &invite.code)?;
        Ok(stream)
    }
}

pub struct InternetStream {
    send: SendStream,
    recv: RecvStream,
    connection: Connection,
    runtime: Handle,
}

impl InternetStream {
    pub fn is_relay_only(&self) -> bool {
        let paths = self.connection.paths();
        paths.iter().any(|path| path.is_relay()) && paths.iter().all(|path| !path.is_ip())
    }

    pub fn closer(&self) -> impl FnOnce() + use<> {
        let connection = self.connection.clone();
        move || connection.close(0u32.into(), b"closed")
    }
}

impl Read for InternetStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.runtime.block_on(async {
            timeout(IO_TIMEOUT, AsyncReadExt::read(&mut self.recv, buffer))
                .await
                .map_err(io::Error::from)?
        })
    }
}

impl Write for InternetStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.runtime.block_on(async {
            timeout(IO_TIMEOUT, AsyncWriteExt::write(&mut self.send, buffer))
                .await
                .map_err(io::Error::from)?
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.runtime.block_on(async {
            timeout(IO_TIMEOUT, AsyncWriteExt::flush(&mut self.send))
                .await
                .map_err(io::Error::from)?
        })
    }
}
