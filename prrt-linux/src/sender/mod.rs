pub(crate) mod common;

#[cfg(all(not(feature = "dtls"), not(feature = "io_uring")))]
mod driver_udp;
#[cfg(all(not(feature = "dtls"), not(feature = "io_uring")))]
pub use driver_udp::SenderDriver as SenderRunner;

#[cfg(feature = "io_uring")]
mod driver_uring;
#[cfg(feature = "io_uring")]
pub use driver_uring::SenderDriver as SenderRunner;

#[cfg(feature = "dtls")]
mod driver_dtls;
#[cfg(feature = "dtls")]
pub use driver_dtls::SenderDriver as SenderRunner;