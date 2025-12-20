#[cfg(not(feature = "dtls"))]
mod udp;

#[cfg(feature = "dtls")]
mod dtls;

#[cfg(not(feature = "dtls"))]
pub(crate) use udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
pub(crate) use dtls::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
pub(crate) use dtls::DtlsThread;
