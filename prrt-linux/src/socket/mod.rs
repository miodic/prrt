pub(crate) mod udp;

#[cfg(feature = "io_uring")]
pub(crate) mod iouring_udp;

#[cfg(feature = "dtls")]
pub(crate) mod dtls;

// Conditionally export the correct UnderlyingSock
#[cfg(all(not(feature = "dtls"), not(feature = "io_uring")))]
pub(crate) use udp::Sock as UnderlyingSock;

#[cfg(all(not(feature = "dtls"), feature = "io_uring"))]
pub(crate) use iouring_udp::Sock as UnderlyingSock;

#[cfg(feature = "dtls")]
pub(crate) use dtls::Sock as UnderlyingSock;
#[cfg(feature = "dtls")]
pub(crate) use dtls::DtlsThread;